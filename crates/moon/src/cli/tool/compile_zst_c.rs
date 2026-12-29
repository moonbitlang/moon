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

//! Hidden generated-C decompression runner for build-system generated commands.

use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io::{self, BufRead, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, bail};
use ruzstd::decoding::{FrameDecoder, StreamingDecoder};

use crate::cli::UniversalFlags;

const ZSTD_FRAME_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
const IO_BUF_SIZE: usize = 64 * 1024;

/// Decompress a zstd-compressed generated C file and pass it to a C compiler,
/// either streamed over stdin or through a temporary `.c` file that is removed
/// after compilation finishes.
#[derive(Debug, clap::Parser)]
pub(crate) struct CompileZstCSubcommand {
    /// The `.c.zst` file produced by `moonc link-core`.
    #[clap(long)]
    input: PathBuf,

    /// Optional temporary `.c` path for compilers or wrappers that require a
    /// source file on disk instead of reading from stdin.
    #[clap(long)]
    temp_file: Option<PathBuf>,

    /// The compiler (or compiler wrapper + compiler) command and its arguments.
    #[clap(
        last = true,
        required = true,
        allow_hyphen_values = true,
        value_name = "COMPILER"
    )]
    compiler: Vec<OsString>,
}

pub(super) fn run_compile_zst_c(
    cli: &UniversalFlags,
    cmd: CompileZstCSubcommand,
) -> anyhow::Result<i32> {
    if cli.dry_run {
        bail!("dry-run is not supported for tool compile-zst-c");
    }

    let (program, args) = cmd
        .compiler
        .split_first()
        .expect("clap requires a compiler command");

    match cmd.temp_file {
        Some(temp_file) => run_with_temp_file(&cmd.input, &temp_file, program, args),
        None => run_with_stdin(&cmd.input, program, args),
    }
}

fn open_non_empty_input(input_path: &Path) -> anyhow::Result<BufReader<File>> {
    let input = File::open(input_path)
        .with_context(|| format!("failed to open generated C input {}", input_path.display()))?;
    let mut reader = BufReader::with_capacity(IO_BUF_SIZE, input);
    let prefix = reader
        .fill_buf()
        .with_context(|| format!("failed to read generated C input {}", input_path.display()))?;
    if prefix.is_empty() {
        bail!("generated C input {} is empty", input_path.display());
    }
    Ok(reader)
}

fn run_with_stdin(input_path: &Path, program: &OsString, args: &[OsString]) -> anyhow::Result<i32> {
    let mut reader = open_non_empty_input(input_path)?;

    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .spawn()
        .with_context(|| format!("failed to run compiler {}", program.to_string_lossy()))?;

    let child_stdin = child
        .stdin
        .take()
        .expect("compiler child should have a piped stdin");
    let mut writer = BufWriter::with_capacity(IO_BUF_SIZE, child_stdin);

    let stream_result = stream_source(&mut reader, &mut writer, true);
    let mut broken_pipe = matches!(stream_result, Ok(StreamOutcome::BrokenPipe));
    let flush_result = if matches!(stream_result, Ok(StreamOutcome::Complete(_))) {
        match writer.flush() {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::BrokenPipe => {
                broken_pipe = true;
                Ok(())
            }
            Err(err) => Err(err),
        }
    } else {
        Ok(())
    };
    // Close stdin before waiting so the compiler observes EOF, discarding any
    // buffered bytes without flushing on error or broken pipe.
    let (child_stdin, _) = writer.into_parts();
    drop(child_stdin);

    let status = child
        .wait()
        .with_context(|| format!("failed to wait for compiler {}", program.to_string_lossy()))?;

    match stream_result {
        Ok(StreamOutcome::Complete(_) | StreamOutcome::BrokenPipe) => {}
        Err(StreamError::Read(err)) => {
            return Err(err).with_context(|| {
                format!("failed to decompress generated C {}", input_path.display())
            });
        }
        Err(StreamError::Write(err)) => {
            return Err(err).with_context(|| {
                format!(
                    "failed to write generated C to compiler {}",
                    program.to_string_lossy()
                )
            });
        }
    }
    if let Err(err) = flush_result {
        return Err(err).with_context(|| {
            format!(
                "failed to flush generated C to compiler {}",
                program.to_string_lossy()
            )
        });
    }

    if !status.success() {
        return Ok(status.code().unwrap_or(1));
    }
    if broken_pipe {
        bail!(
            "compiler {} exited successfully before reading complete generated C input {}",
            program.to_string_lossy(),
            input_path.display()
        );
    }
    Ok(0)
}

fn run_with_temp_file(
    input_path: &Path,
    temp_file: &Path,
    program: &OsString,
    args: &[OsString],
) -> anyhow::Result<i32> {
    // Open and validate the input before touching `--temp-file`, so a missing
    // or empty input can never create or delete a pre-existing file.
    let mut reader = open_non_empty_input(input_path)?;

    if let Some(parent) = temp_file.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).with_context(|| {
            format!("failed to create temporary directory {}", parent.display())
        })?;
    }

    // Acquire exclusive ownership of `--temp-file` before installing the
    // cleanup guard so pre-existing files are never truncated or deleted.
    let output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp_file)
        .map_err(|err| {
            if err.kind() == io::ErrorKind::AlreadyExists {
                anyhow::Error::new(err).context(format!(
                    "failed to create temporary generated C file {} (file already exists; if a previous build was forcibly killed, remove it or run `moon clean`)",
                    temp_file.display()
                ))
            } else {
                anyhow::Error::new(err).context(format!(
                    "failed to create temporary generated C file {}",
                    temp_file.display()
                ))
            }
        })?;
    let mut cleanup = TempFileGuard::new(temp_file);
    {
        let mut writer = BufWriter::with_capacity(IO_BUF_SIZE, output);
        match stream_source(&mut reader, &mut writer, false) {
            Ok(_) => {}
            Err(StreamError::Read(err)) => {
                let (output, _) = writer.into_parts();
                drop(output);
                return Err(err).with_context(|| {
                    format!("failed to decompress generated C {}", input_path.display())
                });
            }
            Err(StreamError::Write(err)) => {
                let (output, _) = writer.into_parts();
                drop(output);
                return Err(err).with_context(|| {
                    format!(
                        "failed to write temporary generated C file {}",
                        temp_file.display()
                    )
                });
            }
        }
        writer.flush().with_context(|| {
            format!(
                "failed to flush temporary generated C file {}",
                temp_file.display()
            )
        })?;
    }

    let status = Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("failed to run compiler {}", program.to_string_lossy()))?;
    cleanup.remove()?;
    Ok(status.code().unwrap_or(1))
}

struct TempFileGuard<'a> {
    path: &'a Path,
    active: bool,
}

impl<'a> TempFileGuard<'a> {
    fn new(path: &'a Path) -> Self {
        Self { path, active: true }
    }

    fn remove(&mut self) -> anyhow::Result<()> {
        if !self.active {
            return Ok(());
        }
        self.active = false;
        match std::fs::remove_file(self.path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err).with_context(|| {
                format!(
                    "failed to remove temporary generated C file {}",
                    self.path.display()
                )
            }),
        }
    }
}

impl Drop for TempFileGuard<'_> {
    fn drop(&mut self) {
        if self.active {
            let _ = std::fs::remove_file(self.path);
        }
    }
}

enum StreamOutcome {
    Complete(u64),
    BrokenPipe,
}

#[derive(Debug)]
enum StreamError {
    Read(anyhow::Error),
    Write(io::Error),
}

fn is_skippable_zstd_magic(magic: [u8; 4]) -> bool {
    // Skippable zstd frames use little-endian magic 0x184D2A50..=0x184D2A5F.
    matches!(magic, [0x50..=0x5F, 0x2A, 0x4D, 0x18])
}

fn is_zstd_magic(prefix: &[u8]) -> bool {
    let Ok(magic) = <[u8; 4]>::try_from(prefix.get(..4).unwrap_or_default()) else {
        return false;
    };
    magic == ZSTD_FRAME_MAGIC || is_skippable_zstd_magic(magic)
}

fn read_next_magic<R: Read>(reader: &mut R) -> Result<Option<[u8; 4]>, StreamError> {
    let mut magic = [0u8; 4];
    let mut read = 0;
    while read < magic.len() {
        let n = reader
            .read(&mut magic[read..])
            .map_err(|err| StreamError::Read(err.into()))?;
        if n == 0 {
            if read == 0 {
                return Ok(None);
            }
            return Err(StreamError::Read(anyhow::anyhow!(
                "unexpected EOF while reading zstd frame magic ({read} trailing bytes)"
            )));
        }
        read += n;
    }
    Ok(Some(magic))
}

fn stream_source<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    tolerate_broken_pipe: bool,
) -> Result<StreamOutcome, StreamError> {
    let prefix = reader
        .fill_buf()
        .map_err(|err| StreamError::Read(err.into()))?;
    if prefix.is_empty() {
        return Err(StreamError::Read(anyhow::anyhow!(
            "generated C input is empty"
        )));
    }
    if !is_zstd_magic(prefix) {
        // FIXME: Remove this uncompressed fallback once the minimum supported
        // moonc emits zstd-compressed `.c.zst` output (compiler/ideas!9869).
        return copy_stream(reader, writer, tolerate_broken_pipe);
    }

    let mut frame_decoder = FrameDecoder::new();
    let mut total_decoded_bytes = 0u64;
    loop {
        let Some(magic) = read_next_magic(reader)? else {
            if total_decoded_bytes == 0 {
                return Err(StreamError::Read(anyhow::anyhow!(
                    "zstd generated C input decoded to 0 bytes"
                )));
            }
            return Ok(StreamOutcome::Complete(total_decoded_bytes));
        };

        if is_skippable_zstd_magic(magic) {
            let mut len_bytes = [0u8; 4];
            reader.read_exact(&mut len_bytes).map_err(|err| {
                StreamError::Read(
                    anyhow::Error::new(err).context("failed to read zstd skippable frame size"),
                )
            })?;
            let skip_len = u64::from(u32::from_le_bytes(len_bytes));
            let mut skipped = 0u64;
            let mut discard = [0u8; 4096];
            while skipped < skip_len {
                let remaining = (skip_len - skipped) as usize;
                let chunk = remaining.min(discard.len());
                let read = reader
                    .read(&mut discard[..chunk])
                    .map_err(|err| StreamError::Read(err.into()))?;
                if read == 0 {
                    return Err(StreamError::Read(anyhow::anyhow!(
                        "unexpected EOF while skipping zstd skippable frame"
                    )));
                }
                skipped += read as u64;
            }
            continue;
        }

        if magic != ZSTD_FRAME_MAGIC {
            let magic_num = u32::from_le_bytes(magic);
            return Err(StreamError::Read(anyhow::anyhow!(
                "invalid zstd frame magic {magic_num:#010x}"
            )));
        }

        let mut descriptor_byte = [0u8; 1];
        reader.read_exact(&mut descriptor_byte).map_err(|err| {
            StreamError::Read(
                anyhow::Error::new(err).context("failed to read zstd frame header descriptor"),
            )
        })?;
        let descriptor = descriptor_byte[0];
        // RFC 8878 §3.1.1.1.1: Reserved_bit (bit 3) must be zero.
        if (descriptor & 0x08) != 0 {
            return Err(StreamError::Read(anyhow::anyhow!(
                "zstd frame header has reserved bit set"
            )));
        }
        let has_content_size = (descriptor >> 6) != 0 || ((descriptor >> 5) & 0x1) != 0;

        let header_prefix = [magic[0], magic[1], magic[2], magic[3], descriptor];
        let frame_reader = io::Cursor::new(header_prefix).chain(&mut *reader);
        let mut decoder = StreamingDecoder::new_with_decoder(frame_reader, &mut frame_decoder)
            .map_err(|err| StreamError::Read(err.into()))?;
        let expected_content_size = has_content_size.then(|| decoder.decoder.content_size());

        match copy_stream(&mut decoder, writer, tolerate_broken_pipe)? {
            StreamOutcome::Complete(frame_bytes) => {
                if !decoder.decoder.is_finished() {
                    return Err(StreamError::Read(anyhow::anyhow!(
                        "truncated zstd frame before trailer"
                    )));
                }
                if let Some(expected_size) = expected_content_size
                    && frame_bytes != expected_size
                {
                    return Err(StreamError::Read(anyhow::anyhow!(
                        "zstd frame content size mismatch: declared {expected_size} bytes, decoded {frame_bytes} bytes"
                    )));
                }
                // Validate the content checksum trailer (low 32 bits of XXH64) when present.
                if let Some(expected) = decoder.decoder.get_checksum_from_data() {
                    let actual = decoder.decoder.get_calculated_checksum().ok_or_else(|| {
                        StreamError::Read(anyhow::anyhow!(
                            "zstd decoder did not compute frame checksum"
                        ))
                    })?;
                    if expected != actual {
                        return Err(StreamError::Read(anyhow::anyhow!(
                            "zstd frame checksum mismatch: expected {expected:#010x}, got {actual:#010x}"
                        )));
                    }
                }
                total_decoded_bytes = total_decoded_bytes.saturating_add(frame_bytes);
            }
            StreamOutcome::BrokenPipe => return Ok(StreamOutcome::BrokenPipe),
        }
    }
}

fn copy_stream<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    tolerate_broken_pipe: bool,
) -> Result<StreamOutcome, StreamError> {
    let mut buf = [0u8; IO_BUF_SIZE];
    let mut written = 0u64;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|err| StreamError::Read(err.into()))?;
        if n == 0 {
            return Ok(StreamOutcome::Complete(written));
        }
        if let Err(err) = writer.write_all(&buf[..n]) {
            if tolerate_broken_pipe && err.kind() == io::ErrorKind::BrokenPipe {
                return Ok(StreamOutcome::BrokenPipe);
            }
            return Err(StreamError::Write(err));
        }
        written = written.saturating_add(n as u64);
    }
}
