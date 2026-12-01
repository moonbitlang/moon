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

//! Length policy for response files, and moonrun's UTF-8 `@file` format.

use std::{
    ffi::{OsStr, OsString},
    io::Write,
    path::Path,
};

use anyhow::Context;
use clap_lex::OsStrExt;
use tempfile::{NamedTempFile, TempPath};

use crate::shlex::{join_native, split_native_args};

/// Leave headroom below the Windows limit of 32,767 UTF-16 code units.
pub const RESPONSE_FILE_THRESHOLD: usize = 16 * 1024;

/// Byte length of the rendered native command. Lossy conversion is only for
/// sizing: process arguments and file contents retain their original spelling.
pub fn command_line_len(program: &OsStr, args: &[OsString]) -> usize {
    let display: Vec<_> = std::iter::once(program)
        .chain(args.iter().map(OsString::as_os_str))
        .map(OsStr::to_string_lossy)
        .collect();
    join_native(display.iter().map(|arg| arg.as_ref())).len()
}

/// Replace the UTF-8 prefix of an oversized argument list with one `@file`.
/// Its owner must keep the returned file alive until the process finishes.
pub fn spill(program: &OsStr, args: &mut Vec<OsString>) -> anyhow::Result<Option<TempPath>> {
    if command_line_len(program, args) < RESPONSE_FILE_THRESHOLD {
        return Ok(None);
    }
    // Only the UTF-8 prefix can move to disk. Keep the suffix in order.
    let prefix: Vec<_> = args.iter().map_while(|arg| arg.to_str()).collect();
    let count = prefix.len();
    if count == 0 {
        return Ok(None);
    }
    let line = join_native(prefix.into_iter());
    let mut file = NamedTempFile::new().context("creating moonrun response file")?;
    file.write_all(line.as_bytes())
        .context("writing moonrun response file")?;
    let path = file.into_temp_path();
    let mut reference = OsString::from("@");
    reference.push(std::path::absolute(&path)?);
    args.splice(..count, [reference]);
    Ok(Some(path))
}

/// Expand only argv[1]. Guest arguments and tokens inside the file stay literal.
pub fn expand(argv: &mut Vec<OsString>) -> anyhow::Result<()> {
    if let Some(path) = argv.get(1).and_then(|arg| arg.strip_prefix("@"))
        && !path.is_empty()
    {
        let path = Path::new(path);
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read moonrun response file {}", path.display()))?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let expanded = split_native_args(text).with_context(|| {
            format!(
                "invalid quoting in moonrun response file {}",
                path.display()
            )
        })?;
        argv.splice(1..2, expanded.into_iter().map(OsString::from));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_at_the_rendered_length_and_roundtrips_the_argument_list() {
        let program = OsStr::new("moonrun");
        let tail = ["", "space 与 引号", r#"a\"b"#, "--", "@literal"].map(OsString::from);
        let fixed = join_native(
            ["moonrun", "x"]
                .into_iter()
                .chain(tail.iter().map(|s| s.to_str().unwrap())),
        )
        .len()
            - 1;
        for len in [RESPONSE_FILE_THRESHOLD - 1, RESPONSE_FILE_THRESHOLD] {
            let original: Vec<_> = std::iter::once(OsString::from("x".repeat(len - fixed)))
                .chain(tail.iter().cloned())
                .collect();
            let mut args = original.clone();
            let file = spill(program, &mut args).unwrap();
            if len < RESPONSE_FILE_THRESHOLD {
                assert!(file.is_none());
                assert_eq!(args, original);
            } else {
                let file = file.unwrap();
                let path = file.to_path_buf();
                assert_eq!(args.len(), 1);
                args.insert(0, program.to_owned());
                expand(&mut args).unwrap();
                assert_eq!(args[1..], original);
                drop(file);
                assert!(!path.exists());
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn keeps_a_non_utf8_path_and_its_suffix_inline() {
        use std::os::unix::ffi::OsStrExt;

        let original = vec![
            OsString::from("x".repeat(RESPONSE_FILE_THRESHOLD)),
            OsStr::from_bytes(b"\xff.wasm").to_owned(),
            "--".into(),
            "@guest".into(),
        ];
        let mut args = original.clone();
        let program = OsStr::new("moonrun");
        let _file = spill(program, &mut args).unwrap().unwrap();
        assert_eq!(args[1..], original[1..]);
        args.insert(0, program.to_owned());
        expand(&mut args).unwrap();
        assert_eq!(args[1..], original);
    }
}
