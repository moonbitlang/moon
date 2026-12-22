// moon: The build system and package manager for MoonBit.
// Copyright (C) 2026 International Digital Economy Academy
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND,
// either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//
// For inquiries, you can contact us via e-mail at jichuruanjian@idea.edu.cn.

//! Streaming extraction of the tar.gz snapshots served by GitHub.

use std::{
    io::{self, BufRead, Read},
    path::{Component, Path, PathBuf},
    time::{Duration, SystemTime},
};

use anyhow::{Context, bail, ensure};
use flate2::bufread::GzDecoder;
use hyper::body::Bytes;
use tokio::io::AsyncWriteExt;

// flate2 preserves the gzip header, DEFLATE and footer state across WouldBlock.
// An exhausted network chunk is not EOF. Only the decoder can end the member.
#[derive(Default)]
struct Chunk(Bytes);

impl BufRead for Chunk {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.0.is_empty() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(&self.0)
    }

    fn consume(&mut self, n: usize) {
        let _ = self.0.split_to(n);
    }
}

impl Read for Chunk {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.fill_buf()?.read(buf)?;
        self.consume(n);
        Ok(n)
    }
}

const BLOCK: usize = 512;

struct SnapshotReader<F> {
    next_chunk: F,
    decoder: GzDecoder<Chunk>,
}

impl<F: AsyncFnMut() -> anyhow::Result<Option<Bytes>>> SnapshotReader<F> {
    async fn read(&mut self, buf: &mut [u8]) -> anyhow::Result<usize> {
        loop {
            match self.decoder.read(buf) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    self.decoder.get_mut().0 = (self.next_chunk)()
                        .await?
                        .context("incomplete gzip stream")?;
                }
                result => return result.context("failed to iterate over archive"),
            }
        }
    }

    async fn read_exact(&mut self, mut buf: &mut [u8]) -> anyhow::Result<()> {
        while !buf.is_empty() {
            let n = self.read(buf).await?;
            ensure!(n != 0, "incomplete tar entry");
            buf = &mut buf[n..];
        }
        Ok(())
    }

    // A tar member may have GNU long names or local PAX records before its
    // actual header. Keep them together for tar to resolve, including PAX size
    // overrides. Only read extension payloads here, never regular file data.
    async fn read_headers(
        &mut self,
        headers: &mut Vec<u8>,
        buf: &mut [u8],
    ) -> anyhow::Result<bool> {
        headers.clear();
        loop {
            let mut block = [0; BLOCK];
            self.read_exact(&mut block).await?;
            if block == [0; BLOCK] {
                ensure!(
                    headers.is_empty(),
                    "tar extension without a following entry"
                );
                return Ok(false);
            }

            let kind = tar::Header::from_byte_slice(&block).entry_type();
            if !(kind.is_gnu_longname()
                || kind.is_gnu_longlink()
                || kind.is_pax_local_extensions()
                || kind.is_pax_global_extensions())
            {
                headers.extend_from_slice(&block);
                return Ok(true);
            }

            // Use the raw entry to validate the extension checksum before
            // trusting its length. Git's global PAX commit record is advisory.
            let mut raw = tar::Archive::new(block.as_slice());
            let entry = raw
                .entries()?
                .raw(true)
                .next()
                .context("missing extension header")??;
            let mut remaining = entry
                .size()
                .checked_next_multiple_of(BLOCK as u64)
                .context("tar extension size overflow")?;
            if !kind.is_pax_global_extensions() {
                headers.extend_from_slice(&block);
            }
            while remaining != 0 {
                let n = remaining.min(buf.len() as u64) as usize;
                self.read_exact(&mut buf[..n]).await?;
                if !kind.is_pax_global_extensions() {
                    headers.extend_from_slice(&buf[..n]);
                }
                remaining -= n as u64;
            }
        }
    }

    async fn write_file(
        &mut self,
        target: &Path,
        header: &tar::Header,
        size: u64,
        buf: &mut [u8],
    ) -> anyhow::Result<()> {
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let mut file = tokio::fs::File::create_new(target).await?;
        let mut remaining = size;
        while remaining != 0 {
            let n = remaining.min(buf.len() as u64) as usize;
            self.read_exact(&mut buf[..n]).await?;
            file.write_all(&buf[..n]).await?;
            remaining -= n as u64;
        }
        file.flush().await?;
        // Match tar's default permission mask and treatment of zero mtimes.
        let file = file.into_std().await;
        if let Ok(seconds) = header.mtime()
            && let Some(time) =
                SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds.max(1)))
        {
            file.set_modified(time)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(header.mode()? & 0o777))?;
        }
        #[cfg(windows)]
        if header.mode()? & 0o200 == 0 {
            let mut permissions = file.metadata()?.permissions();
            permissions.set_readonly(true);
            file.set_permissions(permissions)?;
        }

        let padding = (BLOCK - (size % BLOCK as u64) as usize) % BLOCK;
        self.read_exact(&mut buf[..padding]).await
    }

    // Tar ends before the gzip footer. Drive the decoder through its CRC and
    // length checks, then wait for HTTP EOF so late body errors are observed.
    async fn finish(mut self, buf: &mut [u8]) -> anyhow::Result<()> {
        loop {
            let n = self.read(buf).await?;
            if n == 0 {
                break;
            }
            ensure!(
                buf[..n].iter().all(|&b| b == 0),
                "unexpected data after tar end"
            );
        }
        ensure!(
            self.decoder.get_ref().0.is_empty(),
            "unexpected data after gzip stream"
        );
        while let Some(chunk) = (self.next_chunk)().await? {
            ensure!(chunk.is_empty(), "unexpected data after gzip stream");
        }
        Ok(())
    }
}

/// The caller supplies a new private directory. Defer all links until no
/// regular file can be opened through a link created by the archive.
pub(super) async fn extract(
    next_chunk: impl AsyncFnMut() -> anyhow::Result<Option<Bytes>>,
    destination: &tempfile::TempDir,
) -> anyhow::Result<PathBuf> {
    let mut reader = SnapshotReader {
        next_chunk,
        decoder: GzDecoder::new(Chunk::default()),
    };
    let mut buf = vec![0; 64 * 1024];
    let mut headers = Vec::new();
    let mut deferred = Vec::new();
    let destination = dunce::canonicalize(destination.path())?;

    while reader.read_headers(&mut headers, &mut buf).await? {
        let mut archive = tar::Archive::new(headers.as_slice());
        let entry = archive.entries()?.next().context("missing tar header")??;
        ensure!(
            entry.raw_file_position() == headers.len() as u64,
            "invalid tar extension sequence"
        );
        let path = entry.path()?;
        ensure!(
            path.components()
                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir)),
            "invalid GitHub archive path: {}",
            path.display()
        );
        let kind = entry.header().entry_type();
        if kind.is_dir() || kind.is_symlink() || kind.is_hard_link() {
            ensure!(entry.size() == 0, "unexpected data in directory or link");
            deferred.extend_from_slice(&headers);
        } else {
            ensure!(kind.is_file(), "unsupported GitHub archive entry: {kind:?}");
            reader
                .write_file(
                    &destination.join(&path),
                    entry.header(),
                    entry.size(),
                    &mut buf,
                )
                .await
                .with_context(|| format!("failed to unpack {}", path.display()))?;
        }
    }
    reader.finish(&mut buf).await?;

    // Reuse tar's link containment checks and its child-first directory
    // permission handling. No archive entry may replace an extracted file.
    let mut metadata = tar::Archive::new(deferred.as_slice());
    metadata.set_overwrite(false);
    metadata.unpack(&destination)?;
    let entries = std::fs::read_dir(destination)?.collect::<Result<Vec<_>, _>>()?;
    let [root] = entries.as_slice() else {
        bail!("GitHub source archive must contain exactly one repository directory");
    };
    ensure!(
        root.file_type()?.is_dir(),
        "GitHub source archive root must be a directory"
    );
    Ok(root.path())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};

    fn archive_with_files(files: &[(&str, &[u8])]) -> Bytes {
        let gzip = GzEncoder::new(Vec::new(), Compression::none());
        let mut archive = tar::Builder::new(gzip);
        for &(name, data) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            archive.append_data(&mut header, name, data).unwrap();
        }
        archive.into_inner().unwrap().finish().unwrap().into()
    }

    async fn extract_bytes(
        bytes: impl Into<Bytes>,
        destination: &tempfile::TempDir,
    ) -> anyhow::Result<PathBuf> {
        let mut chunk = Some(bytes.into());
        extract(async || Ok(chunk.take()), destination).await
    }

    #[tokio::test]
    async fn extracts_files_before_the_download_finishes() {
        let second = vec![42; 256 * 1024];
        let mut bytes = archive_with_files(&[("repo/first", b"first"), ("repo/second", &second)]);
        let destination = tempfile::tempdir().unwrap();
        let mut first = Some(bytes.split_to(bytes.len() / 2));
        let mut rest = Some(bytes);
        let root = extract(
            async || {
                if let Some(chunk) = first.take() {
                    return Ok(Some(chunk));
                }
                assert_eq!(
                    std::fs::read(destination.path().join("repo/first")).unwrap(),
                    b"first"
                );
                Ok(rest.take())
            },
            &destination,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(root.join("second")).unwrap(), second);
    }

    #[tokio::test]
    async fn accepts_split_headers_data_padding_and_footer() {
        let bytes = archive_with_files(&[("repo/a", b"one"), ("repo/b", b"two")]);
        let mut chunks = bytes.chunks(1);
        let destination = tempfile::tempdir().unwrap();
        let root = extract(
            async || Ok(chunks.next().map(Bytes::copy_from_slice)),
            &destination,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(root.join("a")).unwrap(), b"one");
        assert_eq!(std::fs::read(root.join("b")).unwrap(), b"two");
    }

    #[tokio::test]
    async fn verifies_gzip_and_http_completion_after_tar_ends() {
        let bytes = archive_with_files(&[("repo/file", b"x")]);
        let footer = bytes.len() - 8;
        let mut corrupt = bytes.to_vec();
        corrupt[footer] ^= 1;
        for bad in [
            Bytes::from(corrupt),
            bytes.slice(..footer),
            bytes.slice(..bytes.len() / 2),
        ] {
            let dst = tempfile::tempdir().unwrap();
            assert!(extract_bytes(bad, &dst).await.is_err());
        }
        let dst = tempfile::tempdir().unwrap();
        let mut chunk = Some(bytes);
        let error = extract(
            async || match chunk.take() {
                Some(bytes) => Ok(Some(bytes)),
                None => bail!("body interrupted"),
            },
            &dst,
        )
        .await
        .unwrap_err();
        assert_eq!(error.root_cause().to_string(), "body interrupted");
    }

    #[tokio::test]
    async fn resolves_git_pax_records_and_gnu_long_names() {
        let gzip = flate2::GzBuilder::new()
            .filename("snapshot.tar")
            .comment("git archive")
            .write(Vec::new(), Compression::fast());
        let mut archive = tar::Builder::new(gzip);
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(tar::EntryType::XGlobalHeader);
        let comment = b"16 comment=hash\n";
        header.set_size(comment.len() as u64);
        header.set_mode(0o644);
        archive
            .append_data(&mut header, "pax_global_header", comment.as_slice())
            .unwrap();

        archive
            .append_pax_extensions([("path", b"repo/pax".as_slice())])
            .unwrap();
        let mut file = tar::Header::new_gnu();
        file.set_mode(0o644);
        file.set_size(3);
        archive
            .append_data(&mut file, "fallback", &b"one"[..])
            .unwrap();
        let long_path = format!("repo/{}", "x".repeat(120));
        archive
            .append_data(&mut file, &long_path, &b"two"[..])
            .unwrap();
        let bytes = archive.into_inner().unwrap().finish().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut chunks = bytes.chunks(3);
        let root = extract(async || Ok(chunks.next().map(Bytes::copy_from_slice)), &dir)
            .await
            .unwrap();
        assert_eq!(std::fs::read(root.join("pax")).unwrap(), b"one");
        assert_eq!(std::fs::read(dir.path().join(long_path)).unwrap(), b"two");
    }

    #[tokio::test]
    async fn validates_the_effective_path_after_pax_overrides() {
        let base = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir_in(base.path()).unwrap();
        let gzip = GzEncoder::new(Vec::new(), Compression::fast());
        let mut archive = tar::Builder::new(gzip);
        archive
            .append_pax_extensions([("path", b"../outside".as_slice())])
            .unwrap();
        let mut file = tar::Header::new_gnu();
        file.set_size(1);
        file.set_mode(0o644);
        archive
            .append_data(&mut file, "repo/safe", &b"x"[..])
            .unwrap();
        let bytes = archive.into_inner().unwrap().finish().unwrap();
        let err = extract_bytes(bytes, &dest).await.unwrap_err();
        assert!(err.to_string().contains("invalid GitHub archive path"));
        assert!(!base.path().join("outside").exists());
    }

    #[tokio::test]
    async fn rejects_invalid_layout() {
        for files in [
            &[][..],
            &[("file", b"".as_slice())],
            &[("one/file", b"".as_slice()), ("two/file", b"".as_slice())],
        ] {
            let destination = tempfile::tempdir().unwrap();
            assert!(
                extract_bytes(archive_with_files(files), &destination)
                    .await
                    .is_err()
            );
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn preserves_executables_and_symlinks() {
        use std::os::unix::fs::PermissionsExt;

        let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut archive = tar::Builder::new(gzip);
        let mut file = tar::Header::new_gnu();
        file.set_size(4);
        file.set_mode(0o755);
        file.set_cksum();
        archive
            .append_data(&mut file, "renamed-repository/script", &b"exit"[..])
            .unwrap();
        let mut link = tar::Header::new_gnu();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_size(0);
        link.set_mode(0o777);
        archive
            .append_link(&mut link, "renamed-repository/alias", "script")
            .unwrap();
        let archive = archive.into_inner().unwrap().finish().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let root = extract_bytes(archive, &destination).await.unwrap();

        assert_eq!(
            root,
            dunce::canonicalize(destination.path())
                .unwrap()
                .join("renamed-repository")
        );
        assert_eq!(std::fs::read(root.join("alias")).unwrap(), b"exit");
        assert_eq!(
            std::fs::read_link(root.join("alias")).unwrap(),
            Path::new("script")
        );
        assert_eq!(
            std::fs::metadata(root.join("script"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rejects_writes_through_escaping_symlinks() {
        let destination = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut archive = tar::Builder::new(gzip);
        let mut link = tar::Header::new_gnu();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_size(0);
        link.set_mode(0o777);
        archive
            .append_link(&mut link, "repo/escape", outside.path())
            .unwrap();
        let mut file = tar::Header::new_gnu();
        file.set_size(0);
        file.set_mode(0o644);
        file.set_cksum();
        archive
            .append_data(&mut file, "repo/escape/file", std::io::empty())
            .unwrap();
        let archive = archive.into_inner().unwrap().finish().unwrap();

        assert!(extract_bytes(archive, &destination).await.is_err());
        assert!(!outside.path().join("file").exists());
    }
}
