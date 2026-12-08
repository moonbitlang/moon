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

use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, ExitStatus};

use moonutil::target::TargetBackend;
use tempfile::TempPath;

use super::section_capture::SectionCapture;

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
/// `mbt_executable` is the final MoonBit executable to run, such as a `.wasm`
/// file in WASM or WASM-GC backends, a `.js` file in JS backend, or a native
/// executable in Native or LLVM backends.
pub(crate) fn command_for(mode: ExecutionMode, mbt_executable: &Path) -> Command {
    command_for_with_moonrun_policy_source_dir(mode, mbt_executable, None, None)
}

/// A prepared test invocation owns its response file throughout execution.
pub(super) struct TestCommand {
    mode: ExecutionMode,
    command: Command,
    _response_file: Option<TempPath>,
}

impl TestCommand {
    pub(super) fn new(
        mode: ExecutionMode,
        mbt_executable: &Path,
        test: &TestArgs,
        moonrun_policy: Option<&Path>,
    ) -> anyhow::Result<Self> {
        match mode {
            ExecutionMode::MoonRun => {
                let program = dunce::simplified(&moonutil::toolchain::BINARIES.moonrun);
                let mut args = moonrun_args(mbt_executable, moonrun_policy, None, false);
                // Bind the option value so filenames starting with a dash stay literal.
                args.insert(0, format!("--test-args={}", test.to_cli_args()).into());
                let file = moonutil::response_file::spill(program.as_os_str(), &mut args)?;
                let mut command = Command::new(program);
                command.args(args);
                Ok(Self {
                    mode,
                    command,
                    _response_file: file,
                })
            }
            ExecutionMode::Node | ExecutionMode::Native => {
                let mut command = command_for(mode, mbt_executable);
                command.arg(test.to_cli_args());
                Ok(Self {
                    mode,
                    command,
                    _response_file: None,
                })
            }
        }
    }

    pub(super) fn command_mut(&mut self) -> &mut Command {
        &mut self.command
    }

    pub(super) async fn run<'a>(
        self,
        coverage: &mut SectionCapture<'a>,
        events: &mut SectionCapture<'a>,
        stderr: impl tokio::io::AsyncWrite + Unpin,
    ) -> anyhow::Result<ExitStatus> {
        match self.mode {
            ExecutionMode::MoonRun => {
                super::run(self.command, &mut [coverage, events], &mut [], stderr).await
            }
            ExecutionMode::Node | ExecutionMode::Native => {
                super::run(self.command, &mut [coverage], &mut [events], stderr).await
            }
        }
    }
}

pub(crate) fn command_for_with_moonrun_policy_source_dir(
    mode: ExecutionMode,
    mbt_executable: &Path,
    moonrun_policy: Option<&Path>,
    policy_source_dir: Option<&Path>,
) -> Command {
    match mode {
        ExecutionMode::MoonRun => {
            moonrun_command(mbt_executable, moonrun_policy, policy_source_dir, false)
        }
        ExecutionMode::Node => {
            let mut cmd = Command::new(moonutil::toolchain::BINARIES.node_or_default());
            cmd.arg("--enable-source-maps");
            cmd.arg(dunce::simplified(mbt_executable));
            cmd
        }
        ExecutionMode::Native => Command::new(dunce::simplified(mbt_executable)),
    }
}

/// Construct the Wasm runner command, keeping runner options before the opaque
/// program arguments. IPC changes execution placement, not the selected policy.
pub(crate) fn moonrun_command(
    mbt_executable: &Path,
    moonrun_policy: Option<&Path>,
    policy_source_dir: Option<&Path>,
    ipc: bool,
) -> Command {
    let mut cmd = Command::new(dunce::simplified(&moonutil::toolchain::BINARIES.moonrun));
    cmd.args(moonrun_args(
        mbt_executable,
        moonrun_policy,
        policy_source_dir,
        ipc,
    ));
    cmd
}

fn moonrun_args(
    mbt_executable: &Path,
    moonrun_policy: Option<&Path>,
    policy_source_dir: Option<&Path>,
    ipc: bool,
) -> Vec<OsString> {
    let mut args = Vec::new();
    if let Some(policy) = moonrun_policy {
        args.extend(["--policy".into(), dunce::simplified(policy).into()]);
    }
    if let Some(source_dir) = policy_source_dir {
        debug_assert!(moonrun_policy.is_some());
        args.extend(["--policy-source-dir".into(), source_dir.into()]);
    }
    if ipc {
        args.push("--daemon".into());
    }
    args.extend([dunce::simplified(mbt_executable).into(), "--".into()]);
    args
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
