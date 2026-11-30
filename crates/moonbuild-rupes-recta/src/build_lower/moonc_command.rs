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

use std::{
    ffi::{OsStr, OsString},
    path::Path,
    process::Command,
};

use super::{LoweredCommand, LoweredResponseFile, LoweringError};

// Keep a portable margin below Windows' 32,767 UTF-16-code-unit process limit.
// UTF-8 byte length is a conservative approximation for this purpose.
const RESPONSE_FILE_THRESHOLD: usize = 16 * 1024;

pub(super) fn lower(
    args: Vec<String>,
    primary_output: &Path,
) -> Result<LoweredCommand, LoweringError> {
    let commandline = LoweredCommand::from(args);
    let (executable, response_args) = commandline
        .args()
        .split_first()
        .expect("moonc command builders always provide an executable");
    let Some(file) = response_file(commandline.inline_command(), response_args, primary_output)?
    else {
        return Ok(commandline);
    };
    let rsp_path_arg = dunce::simplified(&file.path).to_string_lossy();
    let command = moonutil::shlex::join_native(
        [executable.as_str(), "-rsp-file", rsp_path_arg.as_ref()].into_iter(),
    );

    Ok(commandline.with_response_file(command, file))
}

/// Prepare a compiler process outside the build graph. The caller writes the
/// returned response file before spawning the process.
pub fn prepare_moonc_process(
    program: &Path,
    args: &[OsString],
    primary_output: &Path,
) -> Result<(Command, Option<LoweredResponseFile>), LoweringError> {
    // Only sizing uses display strings. Inline execution preserves native paths.
    let display_args: Vec<_> = std::iter::once(program.as_os_str())
        .chain(args.iter().map(OsString::as_os_str))
        .map(OsStr::to_string_lossy)
        .collect();
    let inline = moonutil::shlex::join_native(display_args.iter().map(|arg| arg.as_ref()));
    let file = response_file(&inline, args, primary_output)?;
    let mut command = Command::new(program);
    if let Some(file) = &file {
        command.arg("-rsp-file").arg(dunce::simplified(&file.path));
    } else {
        command.args(args);
    }
    Ok((command, file))
}

fn response_file(
    inline: &str,
    args: &[impl AsRef<OsStr>],
    primary_output: &Path,
) -> Result<Option<LoweredResponseFile>, LoweringError> {
    if inline.len() < RESPONSE_FILE_THRESHOLD {
        return Ok(None);
    }
    Ok(Some(LoweredResponseFile {
        path: primary_output.with_added_extension("rsp"),
        content: encode(args)?,
    }))
}

/// Encode arguments in the line-based format accepted by `moonc -rsp-file`.
fn encode(args: &[impl AsRef<OsStr>]) -> Result<String, LoweringError> {
    let mut content = String::new();
    for (index, arg) in args.iter().enumerate() {
        let arg = arg
            .as_ref()
            .to_str()
            .ok_or(LoweringError::MooncResponseFile {
                index,
                reason: "the argument is not valid UTF-8",
            })?;
        let reason = if arg.is_empty() {
            Some("the argument is empty")
        } else if arg.trim() != arg {
            Some("leading or trailing whitespace would be trimmed")
        } else if arg.contains(['\r', '\n']) {
            Some("line breaks delimit arguments")
        } else if arg.starts_with('#') {
            Some("the argument would be parsed as a comment")
        } else if arg == "-rsp-file" {
            Some("nested response files are not supported")
        } else {
            None
        };

        if let Some(reason) = reason {
            return Err(LoweringError::MooncResponseFile { index, reason });
        }
        content.push_str(arg);
        content.push('\n');
    }
    Ok(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_lower::LoweredCommandExecution;

    #[test]
    fn standalone_process_switches_at_the_rendered_command_limit() -> Result<(), LoweringError> {
        let program = Path::new("moonc-prove");
        let output = Path::new("report.json");
        // The program and its separator also count toward the limit.
        let padding = RESPONSE_FILE_THRESHOLD - "moonc-prove ".len();
        let mut args = [OsString::from("x".repeat(padding - 1))];
        let (command, file) = prepare_moonc_process(program, &args, output)?;
        assert!(file.is_none());
        assert!(command.get_args().eq(&args));

        args[0].push("x");
        let (command, file) = prepare_moonc_process(program, &args, output)?;
        let file = file.expect("command at the threshold should use a response file");
        assert_eq!(file.path, Path::new("report.json.rsp"));
        assert!(
            command
                .get_args()
                .eq([OsStr::new("-rsp-file"), file.path.as_os_str()])
        );
        assert_eq!(file.content, format!("{}\n", "x".repeat(padding)));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn standalone_process_preserves_non_utf8_inline_arguments() -> Result<(), LoweringError> {
        use std::os::unix::ffi::OsStrExt;
        let path = OsStr::from_bytes(b"file\xff");
        let program = Path::new("moonc-prove");
        let output = Path::new("report.json");
        let (command, file) = prepare_moonc_process(program, &[path.to_owned()], output)?;
        assert!(file.is_none());
        assert!(command.get_args().eq([path]));

        let args = ["x".repeat(RESPONSE_FILE_THRESHOLD).into(), path.to_owned()];
        assert!(matches!(
            prepare_moonc_process(program, &args, output),
            Err(LoweringError::MooncResponseFile { index: 1, .. })
        ));
        Ok(())
    }

    #[test]
    fn preserves_logical_args_while_selecting_execution_transport() {
        let output = Path::new("build/pkg.core");
        let short = vec!["moonc".to_owned(), "build-package".to_owned()];
        let lowered = lower(short.clone(), output).expect("short command should lower");
        let LoweredCommandExecution::Inline(command) = lowered.execution() else {
            panic!("short command should remain inline")
        };
        assert_eq!(moonutil::shlex::split_native(command), short);

        let long = vec![
            "moonc".to_owned(),
            "build-package".to_owned(),
            "x".repeat(RESPONSE_FILE_THRESHOLD),
        ];
        let lowered = lower(long.clone(), output).expect("oversized command should lower");
        assert_eq!(lowered.args(), long.as_slice());
        let LoweredCommandExecution::ResponseFile {
            command,
            file: rspfile,
        } = lowered.execution()
        else {
            panic!("oversized command should use a response file")
        };

        assert_eq!(
            moonutil::shlex::split_native(command),
            [
                "moonc".to_owned(),
                "-rsp-file".to_owned(),
                rspfile.path.to_string_lossy().into_owned(),
            ]
        );
        assert_eq!(rspfile.path, Path::new("build/pkg.core.rsp"));
        assert_eq!(rspfile.content.lines().collect::<Vec<_>>(), long[1..]);
    }

    #[test]
    fn rejects_arguments_changed_by_moonc_response_file_parsing() {
        for arg in [
            "",
            " leading",
            "trailing ",
            "line\nbreak",
            "#comment",
            "-rsp-file",
        ] {
            assert!(encode(&[arg.to_owned()]).is_err(), "accepted {arg:?}");
        }
    }
}
