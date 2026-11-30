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

//! Response-file syntax belongs to the tool that opens the file, including
//! when Moon launches that tool through its archive wrapper.

use std::{ops::Range, path::Path};

use moonutil::compiler_flags::ARKind;
use moonutil::shlex::{join_native, join_windows};

use super::{LoweredCommand, LoweredResponseFile, RESPONSE_FILE_THRESHOLD};

pub(super) fn lower_archive(
    command: LoweredCommand,
    first_arg: usize,
    output: &Path,
    kind: ARKind,
) -> LoweredCommand {
    let windows = kind == ARKind::MsvcLib || (kind == ARKind::LlvmAr && cfg!(windows));
    if windows {
        lower(command, first_arg, output, |args| {
            // LIB treats semicolons as comments in command files.
            let range = response_args(args, |_, arg| arg.contains(['\r', '\n', ';']));
            let text = windows_lines(&args[range.clone()]);
            (range, text)
        })
    } else {
        lower(command, first_arg, output, gnu_response_file)
    }
}

pub(super) fn lower(
    command: LoweredCommand,
    first_arg: usize,
    output: &Path,
    prepare: impl FnOnce(&[String]) -> (Range<usize>, String),
) -> LoweredCommand {
    if command.inline_command().len() < RESPONSE_FILE_THRESHOLD {
        return command;
    }

    let args = command.args();
    let (range, content) = prepare(&args[first_arg..]);
    if range.is_empty() {
        return command;
    }

    let path = output.with_added_extension("rsp");
    let at_file = format!("@{}", dunce::simplified(&path).display());
    let launch = join_native(
        args[..first_arg + range.start]
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(at_file.as_str()))
            .chain(args[first_arg + range.end..].iter().map(String::as_str)),
    );
    if launch.len() >= command.inline_command().len() {
        return command;
    }
    command.with_response_file(launch, LoweredResponseFile { path, content })
}

/// n2 writes one response file per action. Keep user @files at their original
/// nesting level and move the largest contiguous run the tool can read.
pub(super) fn response_args(
    args: &[String],
    keep_inline: impl Fn(usize, &str) -> bool,
) -> Range<usize> {
    let mut range = 0..0;
    let mut start = 0;
    let mut size = 0;
    let mut largest = 0;
    for (i, arg) in args.iter().enumerate() {
        if arg.starts_with('@') || keep_inline(i, arg) {
            start = i + 1;
            size = 0;
        } else {
            size += arg.len() + 1;
            if size > largest {
                range = start..i + 1;
                largest = size;
            }
        }
    }
    range
}

/// GNU tools, Apple libtool and TCC accept double-quoted arguments with
/// backslashes and double quotes escaped.
pub(super) fn gnu_response_file(args: &[String]) -> (Range<usize>, String) {
    let range = response_args(args, |_, _| false);
    let mut text = String::new();
    for arg in &args[range.clone()] {
        text.push('"');
        for c in arg.chars() {
            if matches!(c, '\\' | '"') {
                text.push('\\');
            }
            text.push(c);
        }
        text.push_str("\"\n");
    }
    (range, text)
}

/// Ordinary Windows arguments, one per line. The BOM selects UTF-8
/// independently of the Windows code page.
pub(super) fn windows_lines(args: &[String]) -> String {
    let mut text = String::from("\u{feff}");
    for arg in args {
        text.push_str(&join_windows(std::iter::once(arg.as_str())));
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gnu_arguments_preserve_quotes_backslashes_and_empty_strings() {
        let args = [r#"a\b "引号" 'c'"#.into(), "".into()];
        assert_eq!(
            gnu_response_file(&args),
            (0..2, "\"a\\\\b \\\"引号\\\" 'c'\"\n\"\"\n".into())
        );
    }
}
