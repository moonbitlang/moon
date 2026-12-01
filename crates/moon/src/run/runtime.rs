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

//! Handles which runtime to use to run a specific output.

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::Path;
use std::process::Command;

use anyhow::Context;
use moonutil::target::TargetBackend;
use tempfile::TempPath;

#[derive(Clone, Debug)]
pub(crate) struct TestArgs {
    pub(crate) package: String,
    pub(crate) file_and_index: Vec<(String, Vec<std::ops::Range<u32>>)>,
}

impl TestArgs {
    /// Encode `filename:start-end,start-end/...` for all test runtimes.
    /// Compiler test metadata uses basenames, so `/` cannot occur in a name.
    /// Decoders split at the last `:` to preserve colons in Unix filenames.
    pub(crate) fn to_cli_args(&self) -> String {
        use std::fmt::Write;

        let mut args = String::new();
        for (file, ranges) in &self.file_and_index {
            let Some((first, rest)) = ranges.split_first() else {
                continue;
            };
            if !args.is_empty() {
                args.push('/');
            }
            write!(args, "{file}:{}-{}", first.start, first.end).unwrap();
            for range in rest {
                write!(args, ",{}-{}", range.start, range.end).unwrap();
            }
        }
        args
    }
}

/// The runtime mode used to execute one built artifact.
#[derive(Clone, Copy)]
pub(crate) enum ExecutionMode {
    MoonRun,
    Node,
    Native,
}

impl From<TargetBackend> for ExecutionMode {
    fn from(backend: TargetBackend) -> Self {
        match backend {
            TargetBackend::Wasm | TargetBackend::WasmGC => Self::MoonRun,
            TargetBackend::Js => Self::Node,
            TargetBackend::Native | TargetBackend::LLVM => Self::Native,
        }
    }
}

/// Returns a command to run the given MoonBit executable of a specific
/// `backend`. The returning command is suitable for adding more commandline
/// arguments that are directly passed to the MoonBit program being executed.
///
/// If the executable is a test executable, `test` should be passed with the
/// args that are passed to the test executable.
///
/// `mbt_executable` is the final MoonBit executable to run, such as a `.wasm`
/// file in WASM or WASM-GC backends, a `.js` file in JS backend, or a native
/// executable in Native or LLVM backends.
pub(crate) fn command_for(
    mode: ExecutionMode,
    mbt_executable: &Path,
    test: Option<&TestArgs>,
) -> Command {
    command_for_with_moonrun_policy_source_dir(mode, mbt_executable, test, None, None)
}

/// The caller owns the response file until the runner exits.
pub(super) fn test_command(
    mode: ExecutionMode,
    mbt_executable: &Path,
    test: &TestArgs,
    moonrun_policy: Option<&Path>,
) -> anyhow::Result<(Command, Option<TempPath>)> {
    let command = command_for_with_moonrun_policy_source_dir(
        mode,
        mbt_executable,
        Some(test),
        moonrun_policy,
        None,
    );
    if !matches!(mode, ExecutionMode::MoonRun) {
        return Ok((command, None));
    }
    // The generated selection is first and is always UTF-8. Keep any native
    // path that cannot be written as text and all following arguments inline.
    let prefix: Vec<_> = command.get_args().map_while(OsStr::to_str).collect();
    let line = moonutil::shlex::join_native(prefix.iter().copied());
    let tail: Vec<_> = command.get_args().skip(prefix.len()).collect();
    let inline_len = command.get_program().len()
        + 1
        + line.len()
        + tail.iter().map(|arg| 1 + arg.len()).sum::<usize>();
    if inline_len < 16 * 1024 {
        return Ok((command, None));
    }
    let mut file = tempfile::NamedTempFile::new().context("creating moonrun response file")?;
    file.write_all(line.as_bytes())
        .context("writing moonrun response file")?;
    let path = file.into_temp_path();
    let mut at_file = OsString::from("@");
    at_file.push(std::path::absolute(&path)?);
    let mut launch = Command::new(command.get_program());
    launch.arg(at_file).args(tail);
    Ok((launch, Some(path)))
}

pub(crate) fn command_for_with_moonrun_policy_source_dir(
    mode: ExecutionMode,
    mbt_executable: &Path,
    test: Option<&TestArgs>,
    moonrun_policy: Option<&Path>,
    policy_source_dir: Option<&Path>,
) -> Command {
    match mode {
        ExecutionMode::MoonRun => moonrun_command(
            mbt_executable,
            test,
            moonrun_policy,
            policy_source_dir,
            false,
        ),
        ExecutionMode::Node => {
            let mut cmd = Command::new(moonutil::toolchain::BINARIES.node_or_default());
            cmd.arg("--enable-source-maps");
            cmd.arg(dunce::simplified(mbt_executable));
            if let Some(t) = test {
                cmd.arg(t.to_cli_args());
            }
            cmd
        }
        ExecutionMode::Native => {
            let mut cmd = Command::new(dunce::simplified(mbt_executable));
            if let Some(t) = test {
                cmd.arg(t.to_cli_args());
            }
            cmd
        }
    }
}

/// Construct the Wasm runner command, keeping runner options before the opaque
/// program arguments. IPC changes execution placement, not the selected policy.
pub(crate) fn moonrun_command(
    mbt_executable: &Path,
    test: Option<&TestArgs>,
    moonrun_policy: Option<&Path>,
    policy_source_dir: Option<&Path>,
    ipc: bool,
) -> Command {
    let mut cmd = Command::new(dunce::simplified(&moonutil::toolchain::BINARIES.moonrun));
    if let Some(t) = test {
        // Keep filenames beginning with `-` inside the option's value.
        cmd.arg(format!("--test-args={}", t.to_cli_args()));
    }
    if let Some(policy) = moonrun_policy {
        cmd.arg("--policy");
        cmd.arg(dunce::simplified(policy));
    }
    if let Some(source_dir) = policy_source_dir {
        debug_assert!(moonrun_policy.is_some());
        cmd.arg("--policy-source-dir");
        cmd.arg(source_dir);
    }
    if ipc {
        cmd.arg("--daemon");
    }
    cmd.arg(dunce::simplified(mbt_executable));
    cmd.arg("--");
    cmd
}

#[cfg(test)]
mod tests {
    use super::TestArgs;

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn compact_test_args_group_ranges_without_changing_selection_order() {
        let args = TestArgs {
            package: "test/selection".into(),
            file_and_index: vec![
                ("empty.mbt".into(), vec![]),
                ("-Case:测试,e\u{301}.mbt".into(), vec![7..9, 0..2, 7..8]),
                ("{other}.mbt".into(), vec![1..2]),
                ("-Case:测试,e\u{301}.mbt".into(), vec![3..3]),
            ],
        };
        assert_eq!(
            args.to_cli_args(),
            "-Case:测试,e\u{301}.mbt:7-9,0-2,7-8/{other}.mbt:1-2/-Case:测试,e\u{301}.mbt:3-3"
        );
        assert_eq!(
            TestArgs {
                package: "test/selection".into(),
                file_and_index: vec![],
            }
            .to_cli_args(),
            ""
        );
    }
}
