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
use moonbuild::execution::{BuildConfig, BuildInput};
use std::{collections::HashSet, path::PathBuf};

use anyhow::Context;
use moonbuild_rupes_recta::fmt::{
    FmtConfig, FmtMigration, build_execution_plan_for_fmt, build_execution_plan_for_fmt_file,
};
use moonutil::{
    command_output::CommandOutput, diagnostic::DiagnosticReporter, path_normalizer::PathNormalizer,
    project::PackageDirs,
};

use super::selection::select_fmt_packages;

use super::UniversalFlags;

/// Format source code
#[derive(Debug, clap::Parser)]
pub(super) struct FmtSubcommand {
    /// Check only and don't change the source code
    #[clap(long)]
    pub check: bool,

    /// Sort input files
    #[clap(long)]
    pub sort_input: bool,

    /// Warn if code is not properly formatted
    #[clap(long, conflicts_with = "check")]
    pub warn: bool,

    /// Paths to packages, files selecting their containing package, or standalone `.mbtx` scripts
    ///
    /// An explicit `.mbtx` path formats only that script, with or without a surrounding project.
    /// Multiple scripts and package paths can be combined. Without paths, standalone scripts
    /// are excluded from package formatting. `--check` fails if a selected script needs formatting.
    #[clap(name = "PATH")]
    pub path: Vec<PathBuf>,

    /// Extra arguments passed to the formatter (after --)
    #[clap(last = true)]
    pub args: Vec<String>,
}

pub(super) fn run_fmt(
    cli: &UniversalFlags,
    cmd: FmtSubcommand,
    output: &CommandOutput,
) -> anyhow::Result<i32> {
    run_fmt_impl(
        cli,
        FmtConfig {
            check_only: cmd.check,
            warn_only: cmd.warn,
            extra_args: cmd.args,
        },
        &cmd.path,
        output,
        &ManifestDiagnostics::rendered(output, None),
        FmtInvocation::Command,
    )
}

/// Check owns project selection and manifest diagnostics. Its preliminary
/// formatting pass only reports formatter results, using the same output owner.
pub(super) fn check_formatting(
    cli: &UniversalFlags,
    paths: &[PathBuf],
    dirs: &PackageDirs,
    output: &CommandOutput,
    reporter: &ManifestDiagnostics<'_>,
) -> anyhow::Result<i32> {
    run_fmt_impl(
        cli,
        FmtConfig {
            check_only: false,
            warn_only: true,
            extra_args: Vec::new(),
        },
        paths,
        output,
        reporter,
        FmtInvocation::Check(dirs),
    )
}

enum FmtInvocation<'a> {
    Command,
    Check(&'a PackageDirs),
}

fn run_fmt_impl(
    cli: &UniversalFlags,
    fmt_config: FmtConfig,
    paths: &[PathBuf],
    output: &CommandOutput,
    reporter: &ManifestDiagnostics<'_>,
    invocation: FmtInvocation<'_>,
) -> anyhow::Result<i32> {
    let user_log = output.user_log();
    let report_notices = matches!(invocation, FmtInvocation::Command);
    let (scripts, package_paths): (Vec<_>, Vec<_>) = paths
        .iter()
        .partition(|path| path.extension().is_some_and(|ext| ext == "mbtx"));
    let script_dry_run_root = (cli.dry_run && !scripts.is_empty())
        .then(std::env::current_dir)
        .transpose()?;

    // Plan every explicit input before executing anything. Standalone scripts
    // bypass package discovery and dependency resolution, even inside a project.
    let mut plans = Vec::new();
    let mut seen_scripts = HashSet::new();
    for path in scripts {
        let script = cli.source_tgt_dir.single_file_package_dirs(path)?;
        anyhow::ensure!(
            script.file_path.is_file(),
            "formatter input `{}` must be a file",
            path.display()
        );
        if !seen_scripts.insert(script.file_path.clone()) {
            continue;
        }
        let execution_plan = build_execution_plan_for_fmt_file(
            &fmt_config,
            &script.file_path,
            &script.package_dirs.target_dir,
        )?;
        let normalizer = script_dry_run_root.as_deref().map(|root| {
            PathNormalizer::new(root).with_relative_paths(
                root,
                std::iter::once(script.file_path.as_path())
                    .chain(execution_plan.default_output_paths()),
            )
        });
        plans.push((
            script.package_dirs.source_dir,
            script.package_dirs.target_dir,
            BuildInput::new(execution_plan, None),
            normalizer,
        ));
    }

    if paths.is_empty() || !package_paths.is_empty() {
        let selected_dirs;
        let dirs = match invocation {
            FmtInvocation::Command => {
                selected_dirs = cli
                    .source_tgt_dir
                    .query(cli.workspace_env.clone())?
                    .select(user_log)?
                    .package_dirs()?;
                &selected_dirs
            }
            FmtInvocation::Check(dirs) => dirs,
        };
        let mut warnings = Vec::new();
        let discovery = moonbuild_rupes_recta::discover::discover_for_fmt(
            &dirs.source_dir,
            &dirs.project_manifest,
            reporter.sources(),
            &mut warnings,
        )
        .context("Failed to discover project for formatting");
        let resolved = if report_notices {
            let discovery =
                moonbuild::prepare::report_discovery_warnings(warnings, user_log, reporter)
                    .and(discovery);
            reporter.finish(discovery)?
        } else {
            discovery?
        };
        let selected_packages = select_fmt_packages(&resolved, &package_paths, |path| {
            if report_notices {
                user_log.info(format!(
                    "skipping path `{}` because it is not a package in the current work context.",
                    path.display()
                ));
            }
        })?
        .into_iter()
        .map(|(_, pkg_id)| pkg_id)
        .collect::<Vec<_>>();

        if package_paths.is_empty() || !selected_packages.is_empty() {
            let mut migrations = Vec::new();
            let execution_plan = build_execution_plan_for_fmt(
                &resolved,
                &fmt_config,
                &dirs.target_dir,
                &selected_packages,
                &dirs.project_manifest,
                &mut migrations,
            );
            if report_notices {
                for migration in migrations {
                    let message = match migration {
                        FmtMigration::Module { root } => format!(
                            "Migrating to moon.mod at module root '{}', deprecated moon.mod.json is removed.",
                            root.display()
                        ),
                        FmtMigration::Package { package } => format!(
                            "Migrating to moon.pkg in package '{package}', deprecated moon.pkg.json is removed."
                        ),
                    };
                    user_log.warn(message);
                }
            }
            let execution_plan = execution_plan?;
            plans.push((
                dirs.source_dir.clone(),
                dirs.target_dir.clone(),
                BuildInput::new(execution_plan, None),
                None,
            ));
        }
    }

    for (source_dir, target_dir, build_input, normalizer) in plans {
        if cli.dry_run {
            output.write_result(|writer| {
                if let Some(normalizer) = &normalizer {
                    crate::dry_run::write_dry_run_with_normalizer(
                        writer,
                        &build_input,
                        &source_dir,
                        normalizer,
                    )
                } else {
                    crate::dry_run::write_dry_run(writer, &build_input, &source_dir)
                }
            })?;
            continue;
        }
        std::fs::create_dir_all(&target_dir)?;
        let session = moonbuild::compile::BuildSession::new(&target_dir, false, user_log)?;
        let res = session.execute(
            &BuildConfig::default(),
            build_input,
            &[],
            moonbuild::compile::MetadataOutput::Compiler,
        )?;
        res.print_info(cli.quiet || !report_notices, "formatting")?;
    }
    Ok(0)
}
