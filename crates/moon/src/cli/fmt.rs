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
    run_fmt_with_reporter(
        cli,
        cmd,
        output,
        &ManifestDiagnostics::rendered(output, None),
    )
}

pub(super) fn run_fmt_with_reporter(
    cli: &UniversalFlags,
    cmd: FmtSubcommand,
    output: &CommandOutput,
    reporter: &ManifestDiagnostics<'_>,
) -> anyhow::Result<i32> {
    let user_log = output.user_log();
    let fmt_config = FmtConfig {
        check_only: cmd.check,
        warn_only: cmd.warn,
        extra_args: cmd.args.clone(),
    };
    let (scripts, package_paths): (Vec<_>, Vec<_>) = cmd
        .path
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
            script.package_dirs,
            BuildInput::new(execution_plan, None),
            normalizer,
        ));
    }

    if cmd.path.is_empty() || !package_paths.is_empty() {
        let dirs = cli
            .source_tgt_dir
            .query(cli.workspace_env.clone())?
            .select(user_log)?
            .package_dirs()?;
        let mut warnings = Vec::new();
        let discovery = moonbuild_rupes_recta::discover::discover_for_fmt(
            &dirs.source_dir,
            &dirs.project_manifest,
            reporter.sources(),
            &mut warnings,
        )
        .context("Failed to discover project for formatting");
        let discovery = moonbuild::prepare::report_discovery_warnings(warnings, user_log, reporter)
            .and(discovery);
        let resolved = reporter.finish(discovery)?;
        let selected_packages = select_fmt_packages(&resolved, &package_paths, user_log)?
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
            for migration in migrations {
                user_log.warn(match migration {
                    FmtMigration::Module { root } => format!(
                        "Migrating to moon.mod at module root '{}', deprecated moon.mod.json is removed.",
                        root.display()
                    ),
                    FmtMigration::Package { package } => format!(
                        "Migrating to moon.pkg in package '{package}', deprecated moon.pkg.json is removed."
                    ),
                });
            }
            let execution_plan = execution_plan?;
            plans.push((dirs, BuildInput::new(execution_plan, None), None));
        }
    }

    for (dirs, build_input, normalizer) in plans {
        if cli.dry_run {
            output.write_result(|writer| {
                if let Some(normalizer) = &normalizer {
                    crate::dry_run::write_dry_run_with_normalizer(
                        writer,
                        &build_input,
                        &dirs.source_dir,
                        normalizer,
                    )
                } else {
                    crate::dry_run::write_dry_run(writer, &build_input, &dirs.source_dir)
                }
            })?;
            continue;
        }
        std::fs::create_dir_all(&dirs.target_dir)?;
        let session = moonbuild::compile::BuildSession::new(&dirs.target_dir, false, user_log)?;
        let res = session.execute(
            &BuildConfig::default(),
            build_input,
            &[],
            moonbuild::compile::MetadataOutput::Compiler,
        )?;
        res.print_info(cli.quiet, "formatting")?;
    }
    Ok(0)
}
