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

use crate::cli::diagnostic::ManifestDiagnostics;
use crate::cli::target::SurfaceTarget;
use std::{
    ffi::{OsStr, OsString},
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::Context;
use clap::{Subcommand, ValueEnum};
use moonbuild::BuildMeta;
use moonbuild::compile::{BuildSession, MetadataOutput};
use moonbuild::execution::BuildInput;
use moonbuild_rupes_recta::build_plan::ArtifactKey;
use mooncake::cli::AutoSyncFlags;
use moonutil::{
    command_output::CommandOutput, path_normalizer::PathNormalizer, project::PackageDirs,
    target::TargetBackend,
};
use tracing::instrument;

use crate::cli::{
    BuildSubcommand,
    process::{self, ProcessAction},
};

use super::{BuildFlags, UniversalFlags};

/// Run cram tests with project binaries on PATH (experimental)
#[derive(Debug, clap::Parser, Clone)]
#[clap(disable_help_subcommand(true))]
pub(super) struct CramSubcommand {
    #[clap(subcommand)]
    pub command: Option<CramCommand>,
}

#[derive(Clone, Debug, Subcommand)]
pub(super) enum CramCommand {
    Test(CramTestSubcommand),

    #[clap(external_subcommand)]
    External(Vec<String>),
}

/// Build native executables, then run cram tests with their directories on PATH
#[derive(Debug, clap::Parser, Clone)]
pub(super) struct CramTestSubcommand {
    /// Build native release executables
    #[clap(long)]
    pub release: bool,

    /// Native is the only target supported by cram test
    #[clap(long, value_enum)]
    pub target: Option<CramTarget>,

    /// Arguments passed to `moon-cram test`
    #[clap(name = "SCRUT_ARGS", allow_hyphen_values(true), trailing_var_arg(true))]
    pub args: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(super) enum CramTarget {
    Native,
}

#[derive(Debug)]
struct ParsedCramArgs {
    build_flags: BuildFlags,
    auto_sync_flags: AutoSyncFlags,
    cram_args: Vec<String>,
}

#[instrument(skip_all)]
pub(super) fn run_cram(
    cli: &UniversalFlags,
    cmd: CramSubcommand,
    output: &CommandOutput,
) -> anyhow::Result<ProcessAction> {
    match cmd.command {
        Some(CramCommand::Test(cmd)) => run_cram_test(cli, cmd, output),
        Some(CramCommand::External(args)) => {
            Ok(ProcessAction::Delegate(prepare_moon_cram(None, args)?))
        }
        None => Ok(ProcessAction::Delegate(prepare_moon_cram(
            None,
            Vec::<String>::new(),
        )?)),
    }
}

fn run_cram_test(
    cli: &UniversalFlags,
    cmd: CramTestSubcommand,
    output: &CommandOutput,
) -> anyhow::Result<ProcessAction> {
    let user_log = output.user_log();
    let parsed = cram_args(cmd);
    let moon_cram = if cli.dry_run {
        moonutil::toolchain::BINARIES.moon_cram.clone()
    } else {
        resolve_moon_cram()?
    };
    if is_scrut_help_request(&parsed.cram_args) {
        let mut command = Command::new(moon_cram);
        command.args(parsed.cram_args);
        return Ok(ProcessAction::Delegate(command));
    }

    let dirs = cli
        .source_tgt_dir
        .query(cli.workspace_env.clone())?
        .select(user_log)?
        .package_dirs()?;
    let PackageDirs {
        source_dir,
        target_dir,
        ..
    } = &dirs;

    let build_cmd = BuildSubcommand {
        path: Vec::new(),
        build_flags: parsed.build_flags,
        auto_sync_flags: parsed.auto_sync_flags,
        watch: false,
        package: None,
    };

    let preparation_config = moonbuild::prepare::ProjectPreparationConfig::new(
        build_cmd.auto_sync_flags.frozen,
        build_cmd.build_flags.enable_coverage,
    )
    .with_jobs(build_cmd.build_flags.jobs)
    .with_features(build_cmd.build_flags.feature_selection());
    let diagnostics = ManifestDiagnostics::rendered(output, None);
    let discovery = moonbuild::prepare::sync_and_discover_project(
        &preparation_config,
        &dirs,
        user_log,
        &diagnostics,
    );
    let discovered = diagnostics.finish(discovery)?;
    let session = BuildSession::new(target_dir, cli.dry_run, user_log)?;

    let planned_runs = super::build::plan_build_rr_from_discovered(
        &session,
        cli,
        &build_cmd,
        &[TargetBackend::Native],
        discovered,
        &ManifestDiagnostics::rendered(output, Some(&build_cmd.build_flags)),
    )?;

    let executable_dirs = collect_executable_dirs(&planned_runs, source_dir);
    if cli.dry_run {
        output.write_result(|writer| {
            for (_, build_graph) in &planned_runs {
                crate::dry_run::write_dry_run(writer, build_graph, source_dir)?;
            }
            write_dry_run_cram_command(
                writer,
                &moon_cram,
                &parsed.cram_args,
                &executable_dirs,
                source_dir,
            )
        })?;
        return Ok(ProcessAction::Exit(0));
    }

    let cfg = build_cmd
        .build_flags
        .execution_config(&cli.unstable_feature, cli.verbose);
    for (build_meta, build_graph) in planned_runs {
        let result =
            session.execute(&cfg, build_graph, &[&build_meta], MetadataOutput::Compiler)?;
        result.print_info(cli.quiet, "building")?;
        if !result.successful() {
            return Ok(ProcessAction::Exit(result.return_code_for_success()));
        }
    }
    drop(session);

    let mut command = Command::new(moon_cram);
    command.args(parsed.cram_args);
    command.env("PATH", path_with_executable_dirs(&executable_dirs)?);
    Ok(ProcessAction::Delegate(command))
}

pub(super) fn prepare_moon_cram(
    current_dir: Option<&Path>,
    args: impl IntoIterator<Item = impl AsRef<OsStr>>,
) -> anyhow::Result<Command> {
    let mut command = process::command_in_effective_dir(current_dir, resolve_moon_cram_in)?;
    command.args(args);
    Ok(command)
}

fn resolve_moon_cram() -> anyhow::Result<PathBuf> {
    resolve_moon_cram_in(None)
}

fn resolve_moon_cram_in(current_dir: Option<&Path>) -> anyhow::Result<PathBuf> {
    let moon_cram = current_dir.map_or_else(
        || moonutil::toolchain::BINARIES.moon_cram.clone(),
        moonutil::toolchain::moon_cram_in,
    );
    if moon_cram.is_absolute() || moon_cram.components().count() > 1 {
        return Ok(moon_cram);
    }
    let resolved = match current_dir {
        Some(dir) => moonutil::toolchain::resolve_executable_in(&moon_cram, dir),
        None => moonutil::toolchain::resolve_executable(&moon_cram),
    };
    resolved.with_context(|| {
        format!(
            "no such subcommand: `cram`, is `{}` a valid executable accessible via your `PATH`?",
            moon_cram.display()
        )
    })
}

fn cram_args(cmd: CramTestSubcommand) -> ParsedCramArgs {
    let build_flags = BuildFlags {
        release: cmd.release,
        target: cmd
            .target
            .map_or_else(Vec::new, |_| vec![SurfaceTarget::Native]),
        ..Default::default()
    };

    ParsedCramArgs {
        build_flags,
        auto_sync_flags: AutoSyncFlags { frozen: false },
        cram_args: std::iter::once("test".to_string())
            .chain(cmd.args)
            .collect(),
    }
}

fn is_scrut_help_request(cram_args: &[String]) -> bool {
    cram_args
        .iter()
        .skip(1)
        .any(|arg| matches!(arg.as_str(), "--help" | "-h"))
}

fn collect_executable_dirs(
    planned_runs: &[(BuildMeta, BuildInput)],
    source_dir: &Path,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for (build_meta, _) in planned_runs {
        for (artifact, paths) in &build_meta.artifacts {
            if !matches!(artifact, ArtifactKey::Executable { .. }) {
                continue;
            }
            for path in paths {
                let path = absolutize_artifact(source_dir, path);
                if let Some(parent) = path.parent()
                    && !dirs.iter().any(|dir| dir == parent)
                {
                    dirs.push(parent.to_path_buf());
                }
            }
        }
    }
    dirs
}

fn absolutize_artifact(source_dir: &Path, artifact: &Path) -> PathBuf {
    if artifact.is_absolute() {
        artifact.to_path_buf()
    } else {
        source_dir.join(artifact)
    }
}

fn path_with_executable_dirs(executable_dirs: &[PathBuf]) -> anyhow::Result<OsString> {
    let paths = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default();
    std::env::join_paths(executable_dirs.iter().cloned().chain(paths))
        .context("failed to construct PATH for `moon-cram`")
}

fn write_dry_run_cram_command(
    output: &mut dyn Write,
    moon_cram: &Path,
    cram_args: &[String],
    executable_dirs: &[PathBuf],
    source_dir: &Path,
) -> std::io::Result<()> {
    let replacer = PathNormalizer::new(source_dir);
    let mut args = vec![
        format!(
            "PATH={}",
            display_path_with_executable_dirs(executable_dirs, &replacer)
        ),
        replacer.normalize_command_program(&moon_cram.to_string_lossy()),
    ];
    args.extend(
        cram_args
            .iter()
            .map(|arg| replacer.normalize_command_arg(arg)),
    );
    writeln!(
        output,
        "{}",
        moonutil::shlex::join_unix(args.iter().map(String::as_str))
    )
}

fn display_path_with_executable_dirs(
    executable_dirs: &[PathBuf],
    replacer: &PathNormalizer,
) -> String {
    let separator = if cfg!(windows) { ";" } else { ":" };
    executable_dirs
        .iter()
        .map(|dir| replacer.normalize_command_arg(&dir.to_string_lossy()))
        .chain(std::iter::once("$PATH".to_string()))
        .collect::<Vec<_>>()
        .join(separator)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::{Parser, error::ErrorKind};

    fn parse_command(args: &[&str]) -> CramCommand {
        CramSubcommand::try_parse_from(std::iter::once("moon cram").chain(args.iter().copied()))
            .unwrap()
            .command
            .unwrap()
    }

    fn parse(args: &[&str]) -> ParsedCramArgs {
        let CramCommand::Test(cmd) = parse_command(args) else {
            panic!("expected `moon cram test` to parse as the built-in cram test wrapper");
        };
        cram_args(cmd)
    }

    #[test]
    fn parses_release_and_forwards_remaining_args() {
        let parsed = parse(&["test", "--release", "--", "--shell", "bash"]);
        assert!(parsed.build_flags.release);
        assert_eq!(parsed.cram_args, ["test", "--shell", "bash"]);
    }

    #[test]
    fn forwards_scrut_debug_flag() {
        let parsed = parse(&["test", "--debug", "--shell", "bash", "--release"]);
        assert!(!parsed.build_flags.debug);
        assert!(!parsed.build_flags.release);
        assert_eq!(
            parsed.cram_args,
            ["test", "--debug", "--shell", "bash", "--release"]
        );
    }

    #[test]
    fn shows_wrapper_help_for_test_help_flag() {
        let err = CramSubcommand::try_parse_from(["moon cram", "test", "--help"]).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::DisplayHelp);
        let help = err.to_string();
        assert!(help.contains("--release"));
        assert!(help.contains("--target <TARGET>"));
        assert!(help.contains("Arguments passed to `moon-cram test`"));
    }

    #[test]
    fn forwards_scrut_help_flag_after_separator() {
        let parsed = parse(&["test", "--", "--help"]);
        assert_eq!(parsed.cram_args, ["test", "--help"]);
        assert!(is_scrut_help_request(&parsed.cram_args));
    }

    #[test]
    fn forwards_frozen_to_cram() {
        let parsed = parse(&["test", "--frozen", "--debug"]);
        assert!(!parsed.auto_sync_flags.frozen);
        assert_eq!(parsed.cram_args, ["test", "--frozen", "--debug"]);
    }

    #[test]
    fn accepts_native_target() {
        let parsed = parse(&["test", "--target", "native"]);
        assert_eq!(parsed.build_flags.target, [SurfaceTarget::Native]);
    }

    #[test]
    fn rejects_non_native_target() {
        let err =
            CramSubcommand::try_parse_from(["moon cram", "test", "--target=wasm-gc"]).unwrap_err();
        assert!(err.to_string().contains("invalid value"));
    }

    #[test]
    fn delegates_unknown_cram_subcommand() {
        let CramCommand::External(args) = parse_command(&["list", "--json"]) else {
            panic!("expected unknown cram subcommand to parse as external args");
        };
        assert_eq!(args, ["list", "--json"]);
    }

    #[test]
    fn shows_wrapper_help_for_parent_help_flag() {
        let err = CramSubcommand::try_parse_from(["moon cram", "--help"]).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::DisplayHelp);
        let help = err.to_string();
        assert!(help.contains("Run cram tests with project binaries on PATH"));
        assert!(help.contains("test"));
    }

    #[test]
    fn forwards_unknown_short_flag_to_cram() {
        let parsed = parse(&["test", "-j4", "--", "--shell", "bash"]);
        assert_eq!(parsed.build_flags.jobs, None);
        assert_eq!(parsed.cram_args, ["test", "-j4", "--", "--shell", "bash"]);
    }

    #[test]
    fn forwards_args_after_separator() {
        let parsed = parse(&["test", "--release", "--", "--list"]);
        assert!(parsed.build_flags.release);
        assert_eq!(parsed.cram_args, ["test", "--list"]);
    }
}
