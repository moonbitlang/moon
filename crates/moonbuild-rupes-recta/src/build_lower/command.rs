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

use std::path::{Path, PathBuf};

use moonutil::{
    compiler_flags::{CompilerPaths, Toolchain},
    toolchain::BINARIES,
};

use super::compiler::{
    CmdlineAbstraction, MoonArchive, MoonCompileZstC,
    native::{ArchiverConfig, make_archiver_command},
};
use super::native_response_file;
use crate::execution_plan::LoweredCommand;

/// Command data produced by action-specific lowering before common execution
/// metadata and declared outputs are attached.
pub(super) struct BuildCommand {
    /// Input files in addition to artifacts produced by dependency actions.
    pub(super) extra_inputs: Vec<PathBuf>,
    pub(super) commandline: LoweredCommand,
}

impl BuildCommand {
    /// Launch one C compilation through the selected wrapper, retaining both
    /// executables as inputs so replacing the real compiler invalidates it.
    pub(super) fn c_compile(
        toolchain: &Toolchain,
        mut command: Vec<String>,
        mut extra_inputs: Vec<PathBuf>,
    ) -> Self {
        if let Some(wrapper) = toolchain.cc_wrapper() {
            extra_inputs.push(PathBuf::from(&command[0]));
            command.insert(0, wrapper.display().to_string());
        }
        Self {
            extra_inputs,
            commandline: command.into(),
        }
        .with_msvc_env(toolchain)
    }

    /// Wrap one C compilation in `moon tool compile-zst-c` so compressed
    /// generated C is decoded into the compiler's stdin or a temporary `.c`
    /// file removed after compilation.
    pub(super) fn compile_zst_c(mut command: Self, input: &Path, temp_file: Option<&Path>) -> Self {
        let wrapped = MoonCompileZstC {
            input: dunce::simplified(input).into(),
            temp_file: temp_file.map(|path| dunce::simplified(path).into()),
            compiler: command.commandline.args(),
        }
        .build_command(&*BINARIES.moonbuild);
        // The real compiler (or compiler wrapper) is no longer argv[0], so
        // observe it explicitly alongside any underlying compiler already
        // recorded by `BuildCommand::c_compile`.
        if let Some(inner_executable) = command.commandline.executable() {
            let inner_executable = inner_executable.to_owned();
            if !command
                .extra_inputs
                .iter()
                .any(|path| path == &inner_executable)
            {
                command.extra_inputs.push(inner_executable);
            }
        }
        let env = command.commandline.env().to_vec();
        let cwd = command.commandline.cwd().map(Path::to_path_buf);
        command.commandline = LoweredCommand::from(wrapped).with_env(env);
        if let Some(cwd) = cwd {
            command.commandline = command.commandline.with_cwd(cwd);
        }
        command
    }

    /// Create the static archive `archive` from exactly `members`.
    ///
    /// Archivers that update an existing archive in place, such as `ar -r`,
    /// would keep members that are no longer listed. They run through
    /// `moon tool archive`, which deletes the old archive first:
    ///
    /// ```text
    /// moon tool archive --output lib.a -- ar -r -c -s lib.a a.o b.o
    /// ```
    pub(super) fn archive(
        toolchain: &Toolchain,
        config: ArchiverConfig,
        members: &[PathBuf],
        archive: &Path,
        compiler_paths: &CompilerPaths,
    ) -> Self {
        let cc = toolchain.cc().clone();
        let archive_arg = archive.display().to_string();
        let mut command = make_archiver_command(
            cc.clone(),
            config,
            &members
                .iter()
                .map(|member| member.to_string_lossy())
                .collect::<Vec<_>>(),
            &archive_arg,
            compiler_paths,
        );
        let archiver_arg_count = command.commandline.args().len() - 1;
        if cc.archiver_updates_existing_archive() {
            let wrapped = MoonArchive {
                output: archive.into(),
                archiver: command.commandline.args(),
            }
            .build_command(&*BINARIES.moonbuild);
            // The archiver is no longer argv[0], so observe it explicitly.
            command.extra_inputs.push(PathBuf::from(&cc.ar_path));
            command.commandline = wrapped.into();
        }
        let first_arg = command.commandline.args().len() - archiver_arg_count;
        command.commandline = native_response_file::lower_archive(
            command.commandline,
            first_arg,
            archive,
            cc.ar_kind,
        );
        command.with_msvc_env(toolchain)
    }

    /// Finish the common action-lowering boundary.
    ///
    /// Structured commands carry a concrete executable as `argv[0]`. Keep that
    /// tool file alongside the action's other input observations so execution
    /// adapters can invalidate the action when the executable changes in place.
    /// If another input source already provides that path, do not add a second
    /// declaration for the executable.
    pub(super) fn into_lowered_parts<'a>(
        self,
        dependency_paths: impl IntoIterator<Item = &'a Path>,
    ) -> (LoweredCommand, Vec<PathBuf>) {
        let Self {
            mut extra_inputs,
            commandline,
        } = self;
        if let Some(executable) = commandline.executable() {
            let is_dependency = dependency_paths.into_iter().any(|path| path == executable);
            if is_dependency {
                extra_inputs.retain(|path| path != executable);
            } else if !extra_inputs.iter().any(|path| path == executable) {
                extra_inputs.push(executable.to_owned());
            }
        }
        extra_inputs.sort();
        assert!(
            extra_inputs.windows(2).all(|pair| pair[0] != pair[1]),
            "lowered command inputs must be declared once"
        );
        (commandline, extra_inputs)
    }

    pub(super) fn with_cwd(mut self, cwd: PathBuf) -> Self {
        self.commandline = self.commandline.with_cwd(cwd);
        self
    }

    pub(super) fn with_env(mut self, env: Vec<(String, String)>) -> Self {
        self.commandline = self.commandline.with_env(env);
        self
    }

    pub(super) fn with_msvc_env(self, toolchain: &Toolchain) -> Self {
        self.with_env(super::compiler::native::msvc::command_env(toolchain))
    }
}

#[cfg(test)]
mod tests {
    use moonutil::compiler_flags::{ARKind, CC, CCKind};

    use crate::execution_plan::{LoweredCommandExecution, LoweredResponseFile};

    use super::*;

    #[test]
    fn c_wrapper_preserves_argv_environment_and_both_tool_inputs() {
        let compiler = PathBuf::from("toolchain with spaces/cl.exe");
        let wrapper = PathBuf::from("cache tools/sccache.exe");
        let toolchain = Toolchain::from_path_probe(CC {
            cc_kind: CCKind::Msvc,
            cc_path: compiler.display().to_string(),
            ar_kind: ARKind::MsvcLib,
            ar_path: "lib.exe".into(),
            target_triple: None,
            is_env_override: false,
        })
        .with_cc_wrapper(wrapper.clone())
        .with_msvc_environment(moonutil::compiler_flags::MsvcEnvironment {
            command_env: vec![("INCLUDE".into(), "SDK/include".into())],
        });
        let args = vec![
            compiler.display().to_string(),
            "/c".into(),
            "source file.c".into(),
        ];
        let (command, inputs) = BuildCommand::c_compile(&toolchain, args.clone(), vec![])
            .into_lowered_parts(std::iter::empty());
        assert_eq!(
            command.args(),
            [vec![wrapper.display().to_string()], args].concat()
        );
        assert_eq!(command.env(), [("INCLUDE".into(), "SDK/include".into())]);
        assert_eq!(inputs, [wrapper, compiler]);
        assert_eq!(
            command.inline_command(),
            moonutil::shlex::join_native(command.args().iter().map(String::as_str))
        );
    }

    fn archive_with(ar_kind: ARKind, ar_path: &str, members: &[PathBuf]) -> BuildCommand {
        let toolchain = Toolchain::from_path_probe(CC {
            cc_kind: CCKind::Gcc,
            cc_path: "/toolchain/bin/cc".to_string(),
            ar_kind,
            ar_path: ar_path.to_string(),
            target_triple: None,
            is_env_override: false,
        });
        BuildCommand::archive(
            &toolchain,
            ArchiverConfig::default(),
            members,
            Path::new("lib.a"),
            &CompilerPaths {
                include_path: "/toolchain/include".to_string(),
                lib_path: "/toolchain/lib".to_string(),
            },
        )
    }

    #[test]
    fn update_style_archivers_replace_the_archive() {
        let command = archive_with(
            ARKind::GnuAr,
            "/toolchain/bin/ar",
            &["a.o".into(), "b.o".into()],
        );
        // Command construction drops the Windows `\\?\` prefix from tool paths.
        let moon = dunce::simplified(&BINARIES.moonbuild).display().to_string();
        assert_eq!(
            command.commandline.args(),
            [
                moon.as_str(),
                "tool",
                "archive",
                "--output",
                "lib.a",
                "--",
                "/toolchain/bin/ar",
                "-r",
                "-c",
                "-s",
                "lib.a",
                "a.o",
                "b.o",
            ]
        );
        assert_eq!(command.extra_inputs, [PathBuf::from("/toolchain/bin/ar")]);
    }

    #[test]
    fn oversized_archive_shortens_the_outer_process_and_preserves_all_members() {
        let members: Vec<_> = (0..1000)
            .map(|i| PathBuf::from(format!("object directory/档案 member {i:04}.o")))
            .collect();
        for (kind, tool) in [(ARKind::GnuAr, "ar"), (ARKind::MsvcLib, "lib.exe")] {
            let action = archive_with(kind, tool, &members);
            let command = action.commandline;
            let LoweredCommandExecution::ResponseFile {
                command: launch,
                file,
            } = command.execution()
            else {
                panic!("{tool} should use a response file")
            };
            let args = command.args();
            let tool_index = args
                .iter()
                .position(|arg| arg == tool)
                .expect("the logical command contains the real archiver");
            let mut expected = args[..=tool_index].to_vec();
            expected.push("@lib.a.rsp".into());
            assert_eq!(moonutil::shlex::split_native(launch), expected);
            assert_eq!(file.path, Path::new("lib.a.rsp"));
            assert_eq!(
                args.last().expect("archive member"),
                "object directory/档案 member 0999.o"
            );
            assert!(!file.content.contains('\n'));
            let rsp_args = match kind {
                ARKind::MsvcLib => moonutil::shlex::split_windows_args(
                    file.content
                        .strip_prefix('\u{feff}')
                        .expect("UTF-8 BOM for lib.exe"),
                ),
                _ => moonutil::shlex::split_unix(&file.content),
            };
            assert_eq!(rsp_args, args[tool_index + 1..]);
        }
    }

    #[test]
    fn recreating_archivers_run_directly() {
        let command = archive_with(
            ARKind::AppleLibtool,
            "/toolchain/bin/libtool",
            &["a.o".into(), "b.o".into()],
        );
        assert_eq!(
            command.commandline.args(),
            [
                "/toolchain/bin/libtool",
                "-static",
                "-no_warning_for_no_symbols",
                "-o",
                "lib.a",
                "a.o",
                "b.o"
            ]
        );
        assert!(command.extra_inputs.is_empty());
    }

    #[test]
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn archive_wrapper_retains_selected_library_inputs() {
        let toolchain = Toolchain::from_path_probe(CC {
            cc_kind: CCKind::Gcc,
            cc_path: "/toolchain/bin/cc".into(),
            ar_kind: ARKind::GnuAr,
            ar_path: "/toolchain/bin/ar".into(),
            target_triple: None,
            is_env_override: false,
        });
        let command = BuildCommand::archive(
            &toolchain,
            ArchiverConfig {
                archive_moonbitrun: true,
                native_allocator: moonutil::compiler_flags::NativeAllocator::Mimalloc,
            },
            &[PathBuf::from("main.o")],
            Path::new("lib.a"),
            &CompilerPaths {
                include_path: "/toolchain/include".into(),
                lib_path: "/toolchain/lib".into(),
            },
        );
        // Wrapping the archiver must preserve inputs selected during construction.
        assert_eq!(
            command.extra_inputs,
            [
                PathBuf::from("/toolchain/lib/libmoonbitrun.o"),
                PathBuf::from("/toolchain/bin/ar"),
            ]
        );
        assert!(
            command
                .commandline
                .args()
                .iter()
                .any(|arg| arg == "/toolchain/lib/libmoonbitrun.o")
        );
    }

    #[test]
    fn structured_executable_is_derived_from_original_args_and_inputs_are_canonical() {
        let executable = PathBuf::from("toolchain/bin/moonc");
        let commandline = LoweredCommand::from(vec![
            executable.display().to_string(),
            "build-package".to_string(),
        ])
        .with_response_file(
            "transported-command @command.rsp".to_string(),
            LoweredResponseFile {
                path: PathBuf::from("command.rsp"),
                content: "build-package".to_string(),
            },
        );
        let (commandline, inputs) = BuildCommand {
            extra_inputs: vec![
                PathBuf::from("z.mbt"),
                executable.clone(),
                PathBuf::from("a.mbt"),
            ],
            commandline,
        }
        .into_lowered_parts(std::iter::empty());

        assert_eq!(
            inputs,
            vec![PathBuf::from("a.mbt"), executable, PathBuf::from("z.mbt"),]
        );
        assert!(matches!(
            commandline.execution(),
            LoweredCommandExecution::ResponseFile { .. }
        ));
    }
}
