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

use std::path::Path;

use moonutil::compiler_flags::ARKind;
use moonutil::shlex::{join_native, join_windows};

use super::{LoweredCommand, LoweredResponseFile, RESPONSE_FILE_THRESHOLD};

pub(super) fn lower_archive(
    command: LoweredCommand,
    first_arg: usize,
    output: &Path,
    kind: ARKind,
) -> LoweredCommand {
    let windows_quoting = kind == ARKind::MsvcLib || (kind == ARKind::LlvmAr && cfg!(windows));
    lower(command, first_arg, output, windows_quoting)
}

/// The prefix launches the tool (possibly through an archive wrapper).
/// Its complete argument list goes into the response file in one pass.
pub(super) fn lower(
    command: LoweredCommand,
    first_arg: usize,
    output: &Path,
    windows_quoting: bool,
) -> LoweredCommand {
    if command.inline_command().len() < RESPONSE_FILE_THRESHOLD {
        return command;
    }

    let (prefix, args) = command.args().split_at(first_arg);
    let content = if windows_quoting {
        // The BOM selects UTF-8 independently of the Windows code page.
        format!("\u{feff}{}", join_windows(args.iter().map(String::as_str)))
    } else {
        gnu_response_file(args)
    };
    let path = output.with_added_extension("rsp");
    let at_file = format!("@{}", dunce::simplified(&path).display());
    let launch = join_native(
        prefix
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(at_file.as_str())),
    );
    command.with_response_file(launch, LoweredResponseFile { path, content })
}

/// GNU tools, Apple libtool and TCC accept double-quoted arguments with
/// backslashes and double quotes escaped.
fn gnu_response_file(args: &[String]) -> String {
    let mut text = String::new();
    for arg in args {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push('"');
        for c in arg.chars() {
            if matches!(c, '\\' | '"') {
                text.push('\\');
            }
            text.push(c);
        }
        text.push('"');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gnu_arguments_preserve_quotes_backslashes_and_empty_strings() {
        let args = [r#"a\b "引号" 'c'"#.into(), "".into(), "@user.rsp".into()];
        assert_eq!(
            gnu_response_file(&args),
            r#""a\\b \"引号\" 'c'" "" "@user.rsp""#
        );
    }
}
