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
};

use anyhow::{Context, bail, ensure};
use flate2::bufread::GzDecoder;

// tar also accepts EOF at an entry boundary. A GitHub snapshot must have
// an explicit end marker, even when a truncated tar has a valid gzip footer.
struct RequireEndMarker<R>(R);

impl<R: Read> Read for RequireEndMarker<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.0.read(buf)? {
            0 if !buf.is_empty() => Err(io::ErrorKind::UnexpectedEof.into()),
            n => Ok(n),
        }
    }
}

/// Extract into a fresh, private directory supplied by the installer.
pub(super) fn extract(input: impl BufRead, destination: &Path) -> anyhow::Result<PathBuf> {
    let destination = dunce::canonicalize(destination)?;
    let mut gzip = GzDecoder::new(input);
    let mut archive = tar::Archive::new(RequireEndMarker(&mut gzip));
    archive.set_overwrite(false);

    // Inspect resolved paths (including PAX and GNU overrides) so that a
    // traversal attempt fails the install instead of silently skipping a file.
    let mut links = Vec::new();
    let mut directories = Vec::new();
    for entry in archive.entries()? {
        let mut entry = entry.context("failed to iterate over archive")?;
        let kind = entry.header().entry_type();
        if kind.is_pax_global_extensions() {
            continue; // Git records the commit ID in a global PAX header.
        }
        let path = entry.path()?;
        ensure!(
            path.components()
                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir)),
            "invalid GitHub archive path: {}",
            path.display()
        );
        if kind.is_file() {
            entry.unpack_in(&destination)?;
        } else {
            ensure!(entry.size() == 0, "unexpected data in directory or link");
            if kind.is_dir() {
                directories.push(entry);
            } else if kind.is_symlink() || kind.is_hard_link() {
                links.push(entry);
            } else {
                bail!("unsupported GitHub archive entry: {kind:?}");
            }
        }
    }

    // Write regular files before creating any links. Apply directory modes
    // child first, as Archive::unpack does, so parents can be read-only.
    directories.sort_by(|a, b| b.path_bytes().cmp(&a.path_bytes()));
    for mut entry in links.into_iter().chain(directories) {
        entry.unpack_in(&destination)?;
    }

    // tar stops at the first zero header. Consume the padding to force gzip
    // to verify CRC and length, then check the underlying response for EOF.
    let mut buf = [0; 8192];
    loop {
        let n = gzip.read(&mut buf)?;
        if n == 0 {
            break;
        }
        ensure!(
            buf[..n].iter().all(|&b| b == 0),
            "unexpected data after tar end"
        );
    }
    ensure!(
        gzip.into_inner().fill_buf()?.is_empty(),
        "unexpected data after gzip stream"
    );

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
    use super::super::unpack_github_response;
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use hyper::body::{Body, Bytes, Frame};
    use std::{
        io::BufReader,
        pin::Pin,
        task::{Context, Poll},
    };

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

    // A pull-based response lets the test observe each read without timers
    // or relying on socket buffering.
    struct Frames<I>(I);

    impl<I: Iterator<Item = io::Result<Bytes>> + Unpin> Body for Frames<I> {
        type Data = Bytes;
        type Error = io::Error;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
        ) -> Poll<Option<io::Result<Frame<Bytes>>>> {
            Poll::Ready(self.0.next().map(|chunk| chunk.map(Frame::data)))
        }
    }

    #[tokio::test]
    async fn extracts_files_before_the_download_finishes() {
        let second = vec![42; 256 * 1024];
        let mut bytes = archive_with_files(&[("repo/first", b"first"), ("repo/second", &second)]);
        let destination = tempfile::tempdir().unwrap();
        let first_file = destination.path().join("repo/first");
        let first = bytes.split_to(bytes.len() / 2);
        let chunks = std::iter::once(Ok(first)).chain(std::iter::once_with(move || {
            assert_eq!(std::fs::read(first_file).unwrap(), b"first");
            Ok(bytes)
        }));
        let response = http::Response::new(reqwest::Body::wrap(Frames(chunks)));
        let root = unpack_github_response(response.into(), destination.path().to_owned())
            .await
            .unwrap();
        assert_eq!(std::fs::read(root.join("second")).unwrap(), second);
    }

    #[tokio::test]
    async fn propagates_http_errors_after_the_gzip_footer() {
        let bytes = archive_with_files(&[("repo/file", b"x")]);
        let destination = tempfile::tempdir().unwrap();
        let chunks = [Ok(bytes), Err(io::Error::other("body interrupted"))];
        let response = http::Response::new(reqwest::Body::wrap(Frames(chunks.into_iter())));
        let err = unpack_github_response(response.into(), destination.path().to_owned())
            .await
            .unwrap_err();
        assert!(format!("{err:#}").contains("body interrupted"), "{err:#}");
    }

    #[test]
    fn accepts_split_headers_data_padding_and_footer() {
        let bytes = archive_with_files(&[("repo/a", b"one"), ("repo/b", b"two")]);
        let destination = tempfile::tempdir().unwrap();
        let root = extract(BufReader::with_capacity(1, &bytes[..]), destination.path()).unwrap();
        assert_eq!(std::fs::read(root.join("a")).unwrap(), b"one");
        assert_eq!(std::fs::read(root.join("b")).unwrap(), b"two");
    }

    #[test]
    fn verifies_gzip_and_rejects_trailing_bytes() {
        let bytes = archive_with_files(&[("repo/file", b"x")]);
        let footer = bytes.len() - 8;
        for offset in [footer, footer + 4] {
            let mut corrupt = bytes.to_vec();
            corrupt[offset] ^= 1;
            let dst = tempfile::tempdir().unwrap();
            assert!(extract(&corrupt[..], dst.path()).is_err());
        }
        for bad in [&bytes[..footer], &bytes[..bytes.len() / 2]] {
            let dst = tempfile::tempdir().unwrap();
            assert!(extract(bad, dst.path()).is_err());
        }
        let dst = tempfile::tempdir().unwrap();
        let err = extract((&bytes[..]).chain(&b"extra"[..]), dst.path()).unwrap_err();
        assert!(err.to_string().contains("unexpected data after gzip"));
    }

    #[test]
    fn requires_a_tar_end_marker_and_only_zero_padding() {
        use std::io::Write;
        let bytes = archive_with_files(&[("repo/file", b"x")]);
        let mut tar = Vec::new();
        GzDecoder::new(&bytes[..]).read_to_end(&mut tar).unwrap();
        // One padded file followed by the two end blocks written by tar.
        let end = tar.len() - 1024;
        tar[end + 512] = 1;
        for invalid in [&tar[..end], &tar[..]] {
            let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
            gzip.write_all(invalid).unwrap();
            let dst = tempfile::tempdir().unwrap();
            assert!(extract(&gzip.finish().unwrap()[..], dst.path()).is_err());
        }
    }

    #[test]
    fn resolves_git_pax_records_and_gnu_long_names() {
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
        let root = extract(BufReader::with_capacity(3, &bytes[..]), dir.path()).unwrap();
        assert_eq!(std::fs::read(root.join("pax")).unwrap(), b"one");
        assert_eq!(std::fs::read(dir.path().join(long_path)).unwrap(), b"two");
    }

    #[test]
    fn validates_the_effective_path_after_pax_overrides() {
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
        let err = extract(&bytes[..], dest.path()).unwrap_err();
        assert!(err.to_string().contains("invalid GitHub archive path"));
        assert!(!base.path().join("outside").exists());
    }

    #[test]
    fn rejects_invalid_layout() {
        for files in [
            &[][..],
            &[("file", b"".as_slice())],
            &[("one/file", b"".as_slice()), ("two/file", b"".as_slice())],
        ] {
            let destination = tempfile::tempdir().unwrap();
            assert!(extract(&archive_with_files(files)[..], destination.path()).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn preserves_executables_and_symlinks() {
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
        let root = extract(&archive[..], destination.path()).unwrap();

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
    #[test]
    fn rejects_writes_through_escaping_symlinks() {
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

        assert!(extract(&archive[..], destination.path()).is_err());
        assert!(!outside.path().join("file").exists());
    }
}
