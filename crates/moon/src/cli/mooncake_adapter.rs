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
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use crate::cli::UniversalFlags;
use anyhow::bail;
use mooncake::cli::{
    DeprecateSubcommand, MooncakeSubcommands, PackageSubcommand, PublishSubcommand,
};
use mooncake::registry::{RegistryClient, RegistryRelease};
use moonutil::command_output::CommandOutput;
use moonutil::user_log::UserLog;
use serde::Serialize;

use super::{process, search::sanitize_registry_text};

// TODO: Send mooncake::cli::MooncakeFlags once supported mooncake releases accept
// payloads without Moon's `trace`, `unstable_feature`, and legacy `build_graph`
// fields. Until then, preserve the complete existing stdin representation.
#[derive(Serialize)]
struct LegacyMooncakeFlags {
    #[serde(flatten)]
    flags: UniversalFlags,
    build_graph: bool,
}

pub(super) fn execute_cli<T: Serialize>(
    cli: UniversalFlags,
    cmd: T,
    args: &[&str],
    display_name: &str,
) -> anyhow::Result<i32> {
    let current_moon = std::env::current_exe()?;
    let mut child = Command::new(&*moonutil::toolchain::BINARIES.mooncake)
        .args(args)
        .env("MOON_OVERRIDE", current_moon)
        .stdout(Stdio::inherit())
        .stdin(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;

    match child.stdin.take() {
        Some(mut stdin) => {
            let data = (
                LegacyMooncakeFlags {
                    flags: cli,
                    build_graph: false,
                },
                cmd,
            );
            serde_json::ser::to_writer(&mut stdin, &data)?;
        }
        _ => {
            eprintln!("failed to open stdin");
        }
    }

    let status = child.wait()?;
    if status.success() {
        Ok(0)
    } else {
        bail!("`moon {}` failed", display_name)
    }
}

pub(super) fn prepare_direct(current_dir: Option<&Path>, args: &[&str]) -> anyhow::Result<Command> {
    let current_moon = std::env::current_exe()?;
    let mut command = process::command_in_effective_dir(current_dir, |current_dir| {
        Ok(current_dir.map_or_else(
            || moonutil::toolchain::BINARIES.mooncake.clone(),
            moonutil::toolchain::mooncake_in,
        ))
    })?;
    command
        .args(args)
        .env("MOONCAKE_ALLOW_DIRECT", "1")
        .env("MOON_OVERRIDE", current_moon)
        .stdout(Stdio::inherit())
        .stdin(Stdio::inherit())
        .stderr(Stdio::inherit());
    Ok(command)
}

pub(super) fn publish_cli(
    mut cli: UniversalFlags,
    cmd: PublishSubcommand,
    user_log: &UserLog,
) -> anyhow::Result<i32> {
    select_mooncake_module(&mut cli, "publish", user_log)?;
    execute_cli(
        cli,
        MooncakeSubcommands::Publish(cmd),
        &["--read-args-from-stdin"],
        "publish",
    )
}

pub(super) fn package_cli(
    mut cli: UniversalFlags,
    cmd: PackageSubcommand,
    user_log: &UserLog,
) -> anyhow::Result<i32> {
    select_mooncake_module(&mut cli, "package", user_log)?;
    execute_cli(
        cli,
        MooncakeSubcommands::Package(cmd),
        &["--read-args-from-stdin"],
        "package",
    )
}

pub(super) fn deprecate_cli(
    mut cli: UniversalFlags,
    cmd: DeprecateSubcommand,
    output: &CommandOutput,
) -> anyhow::Result<i32> {
    if cli.dry_run {
        if cmd.module.contains('@') {
            bail!(
                "version-specific deprecation is not supported; specify a module without @version"
            );
        }
        // Read the same live version list as `moon view`. The preview never
        // invokes the publishing backend or sends it a mutation request.
        let manifest = super::runtime::run_http(
            RegistryClient::configured(output.user_log())
                .module_manifest(&cmd.module.as_str().into(), None),
        )?;
        output
            .write_result(|writer| render_deprecation_preview(writer, &cmd, &manifest.versions))?;
        Ok(0)
    } else {
        // Moon already applied -C; the backend inherits the effective directory.
        cli.source_tgt_dir.cwd = None;
        execute_cli(
            cli,
            MooncakeSubcommands::Deprecate(cmd),
            &["--read-args-from-stdin"],
            "deprecate",
        )
    }
}

pub(super) fn render_deprecation_preview(
    writer: &mut dyn Write,
    cmd: &DeprecateSubcommand,
    versions: &[RegistryRelease],
) -> std::io::Result<()> {
    let module = sanitize_registry_text(&cmd.module);
    if versions.is_empty() {
        return writeln!(writer, "No published versions found for {module}.");
    }
    for release in versions {
        if let Some(reason) = &cmd.reason {
            writeln!(
                writer,
                "Would deprecate {module}@{}: {}",
                release.version,
                sanitize_registry_text(reason)
            )?;
        } else {
            writeln!(writer, "Would restore {module}@{}", release.version)?;
        }
    }
    Ok(())
}

fn select_mooncake_module(
    cli: &mut UniversalFlags,
    command: &str,
    user_log: &UserLog,
) -> anyhow::Result<()> {
    let project = cli
        .source_tgt_dir
        .query(cli.workspace_env.clone())?
        .select(user_log)?;
    let project = project.context();
    if project.selected_module().is_none() {
        bail!(
            "`moon {command}` cannot infer a target module in workspace `{}`. Run it from a workspace member or use `moon -C <member> {command} ...`.",
            project.root().display(),
        );
    }
    cli.source_tgt_dir.cwd = None;
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::{Parser, error::ErrorKind};
    use serde_json::json;

    use super::*;
    use crate::cli::{MoonBuildCli, MoonBuildSubcommands};

    #[test]
    fn legacy_stdin_payload_is_preserved_and_accepted_by_mooncake_flags() {
        let cli = MoonBuildCli::try_parse_from([
            "moon",
            "-C",
            "project",
            "--target-dir",
            "output",
            "--trace",
            "--verbose",
            "--dry-run",
            "-Z",
            "rr_export_module_graph",
            "package",
            "--frozen",
            "--list",
        ])
        .unwrap();
        let Some(MoonBuildSubcommands::Package(command)) = cli.subcommand else {
            panic!("expected the package command");
        };
        let payload = serde_json::to_value((
            LegacyMooncakeFlags {
                flags: cli.flags,
                build_graph: false,
            },
            MooncakeSubcommands::Package(command),
        ))
        .unwrap();
        let command = json!({"Package": {
            "auto_sync_flags": {"frozen": true},
            "list": true,
        }});
        // Keep the fields required by existing binaries, including Moon-only
        // options, until the supported receivers accept the narrower payload.
        assert_eq!(
            payload,
            json!([{
                "source_tgt_dir": {"cwd": "project", "target_dir": "output"},
                "quiet": false,
                "verbose": true,
                "trace": true,
                "dry_run": true,
                "unstable_feature": "rr_export_module_graph",
                "build_graph": false,
            }, command])
        );

        let (flags, decoded_command): (mooncake::cli::MooncakeFlags, MooncakeSubcommands) =
            serde_json::from_value(payload).unwrap();
        assert!(matches!(
            flags.workspace_env,
            moonutil::project::WorkspaceEnv::Auto
        ));
        // A new receiver reads all package-management options without carrying
        // the sender's build flags into its own CLI or serialized representation.
        assert_eq!(
            serde_json::to_value((flags, decoded_command)).unwrap(),
            json!([{
                "source_tgt_dir": {"cwd": "project", "target_dir": "output"},
                "quiet": false,
                "verbose": true,
                "dry_run": true,
            }, command])
        );
    }

    #[test]
    fn deprecate_preserves_the_private_command_payload() {
        for (args, reason, undo) in [
            (
                vec!["--reason", "  Use the replacement module instead.\n"],
                Some("  Use the replacement module instead.\n"),
                false,
            ),
            (vec!["--reason", " "], Some(" "), false),
            (vec!["--undo"], None, true),
        ] {
            let cli = MoonBuildCli::try_parse_from(
                ["moon", "deprecate", "Owner/nested/pkg?x#%2F"]
                    .into_iter()
                    .chain(args),
            )
            .unwrap();
            let Some(MoonBuildSubcommands::Deprecate(command)) = cli.subcommand else {
                panic!("expected the built-in deprecate command");
            };
            assert_eq!(
                serde_json::to_value(MooncakeSubcommands::Deprecate(command)).unwrap(),
                json!({"Deprecate": {
                    "module": "Owner/nested/pkg?x#%2F",
                    "reason": reason,
                    "undo": undo,
                }})
            );
        }
    }

    #[test]
    fn deprecation_preview_rejects_version_selectors_before_lookup() {
        let cli = MoonBuildCli::try_parse_from([
            "moon",
            "deprecate",
            "Owner/module@1.0.0",
            "--undo",
            "--dry-run",
        ])
        .unwrap();
        let Some(MoonBuildSubcommands::Deprecate(command)) = cli.subcommand else {
            panic!("expected the built-in deprecate command");
        };
        let error = deprecate_cli(
            cli.flags,
            command,
            &CommandOutput::new(log::LevelFilter::Error),
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "version-specific deprecation is not supported; specify a module without @version"
        );
    }

    #[test]
    fn deprecate_requires_a_module_and_exactly_one_action() {
        for args in [
            vec!["moon", "deprecate"],
            vec!["moon", "deprecate", "--undo"],
            vec!["moon", "deprecate", "Owner/module"],
        ] {
            assert_eq!(
                MoonBuildCli::try_parse_from(args).unwrap_err().kind(),
                ErrorKind::MissingRequiredArgument
            );
        }
        assert_eq!(
            MoonBuildCli::try_parse_from([
                "moon",
                "deprecate",
                "Owner/module",
                "--reason",
                "reason",
                "--undo",
            ])
            .unwrap_err()
            .kind(),
            ErrorKind::ArgumentConflict
        );
        assert!(
            MoonBuildCli::try_parse_from(["moon", "deprecate", "Owner/module", "--reason", ""])
                .is_err()
        );
    }
}
