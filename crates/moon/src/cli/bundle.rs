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

use crate::cli::UniversalFlags;
use crate::cli::diagnostic::ManifestDiagnostics;
use crate::cli::target::{SurfaceTarget, lower_surface_targets};
use anyhow::Context;
use moonbuild::BuildMeta;
use moonbuild::compile::{BuildRequest, BuildSession, MetadataOutput};
use moonbuild::execution::BuildInput;
use moonbuild_rupes_recta::BuildConfiguration;
use moonbuild_rupes_recta::{RunMode, build_lower::WarningCondition, intent::UserIntent};
use mooncake::cli::AutoSyncFlags;
use moonutil::{command_output::CommandOutput, project::PackageDirs, target::TargetBackend};
use tracing::instrument;

use super::{BuildFlags, build_flags::BuildExecutionFlags};

/// Bundle the module
#[derive(Debug, clap::Parser)]
#[clap(hide(true))]
pub(super) struct BundleSubcommand {
    /// Select output target
    #[clap(long, value_delimiter = ',')]
    pub target: Vec<SurfaceTarget>,

    /// Sort input files (accepted for compatibility)
    #[clap(long)]
    pub sort_input: bool,

    #[clap(flatten)]
    pub execution: BuildExecutionFlags,

    /// Bundle all targets
    #[clap(long)]
    pub all: bool,

    #[clap(flatten)]
    pub auto_sync_flags: AutoSyncFlags,
}

#[instrument(skip_all)]
pub(super) fn run_bundle(
    cli: UniversalFlags,
    cmd: BundleSubcommand,
    output: &CommandOutput,
) -> anyhow::Result<i32> {
    let dirs = cli
        .source_tgt_dir
        .query(cli.workspace_env.clone())?
        .select(output.user_log())?
        .package_dirs()?;

    let mut surface_targets = cmd.target;
    if cmd.all {
        surface_targets.push(SurfaceTarget::All);
    }
    let targets = lower_surface_targets(&surface_targets);
    let flags = cmd.execution.to_build_flags();
    let frozen = cmd.auto_sync_flags.frozen;
    let preparation =
        moonbuild::prepare::ProjectPreparationConfig::new(frozen, flags.enable_coverage)
            .with_jobs(flags.jobs);
    let diagnostics = ManifestDiagnostics::rendered(output, Some(&flags));
    let discovered = diagnostics.finish(moonbuild::prepare::sync_and_discover_project(
        &preparation,
        &dirs,
        output.user_log(),
        &diagnostics,
    ))?;
    let result =
        run_bundle_rr_from_discovered(&cli, &flags, frozen, &dirs, &targets, discovered, output);
    match targets.as_slice() {
        [] => result,
        [target] => result.with_context(|| format!("failed to run bundle for target {target:?}")),
        _ => result.with_context(|| format!("failed to run bundle for targets {targets:?}")),
    }
}

/// Plans and executes a bundle under one target-directory lock.
fn run_bundle_rr_from_discovered(
    cli: &UniversalFlags,
    flags: &BuildFlags,
    frozen: bool,
    dirs: &PackageDirs,
    selected_target_backends: &[TargetBackend],
    discovered: moonbuild_rupes_recta::DiscoveredProject,
    output: &CommandOutput,
) -> anyhow::Result<i32> {
    let session = BuildSession::new(&dirs.target_dir, cli.dry_run, output.user_log())?;
    let source_dir = &dirs.source_dir;
    let planned_runs = plan_bundle_rr_from_discovered(
        &session,
        cli,
        flags,
        frozen,
        selected_target_backends,
        discovered,
        &ManifestDiagnostics::rendered(output, Some(flags)),
    )?;

    if cli.dry_run {
        output.write_result(|writer| {
            let build_inputs = planned_runs.into_iter().map(|(_, input)| input).collect();
            let build_input = BuildInput::compose(build_inputs).map_err(std::io::Error::other)?;
            crate::dry_run::write_dry_run(writer, &build_input, source_dir)
        })?;
        Ok(0)
    } else {
        let (build_metas, build_inputs): (Vec<_>, Vec<_>) = planned_runs.into_iter().unzip();
        let build_input = BuildInput::compose(build_inputs)?;

        let result = session.execute(
            &flags.execution_config(&cli.unstable_feature, cli.verbose),
            build_input,
            &build_metas.iter().collect::<Vec<_>>(),
            MetadataOutput::Compiler,
        )?;
        result.print_info(cli.quiet, "bundling")?;
        Ok(result.return_code_for_success())
    }
}

/// Selects backends, resolves packages, then plans one bundle per backend.
pub(super) fn plan_bundle_rr_from_discovered(
    session: &BuildSession,
    cli: &UniversalFlags,
    flags: &BuildFlags,
    frozen: bool,
    selected_target_backends: &[TargetBackend],
    discovered: moonbuild_rupes_recta::DiscoveredProject,
    reporter: &ManifestDiagnostics<'_>,
) -> anyhow::Result<Vec<(BuildMeta, BuildInput)>> {
    let user_log = session.user_log();
    let target_backends = if selected_target_backends.is_empty() {
        vec![
            super::selection::local_modules_preferred_target(&discovered, user_log)
                .unwrap_or_default(),
        ]
    } else {
        selected_target_backends.to_vec()
    };
    let configurations = target_backends
        .iter()
        .map(|&backend| flags.configuration(backend, RunMode::Bundle))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let resolved_project =
        reporter.finish_resolution(discovered.resolve_packages(&target_backends), user_log)?;
    configurations
        .into_iter()
        .map(|configuration| {
            plan_bundle_rr_from_resolved(
                session,
                cli,
                flags,
                frozen,
                configuration,
                resolved_project.clone(),
            )
        })
        .collect()
}

fn plan_bundle_rr_from_resolved(
    session: &BuildSession,
    cli: &UniversalFlags,
    flags: &BuildFlags,
    frozen: bool,
    configuration: BuildConfiguration,
    resolved_project: moonbuild_rupes_recta::ResolvedProject,
) -> anyhow::Result<(BuildMeta, BuildInput)> {
    let mut compile_config = flags.compile_config(
        cli,
        configuration,
        session.target_dir(),
        RunMode::Bundle,
        session.user_log(),
        &resolved_project,
    )?;
    compile_config.warning_condition = if flags.deny_warn {
        WarningCondition::Deny
    } else {
        WarningCondition::Allow
    };
    let wasm_objects = compile_config.backend().supports_prebuilt_wasm_objects();
    let intent = bundle_user_intent(&resolved_project, wasm_objects);
    session.plan(compile_config, intent, resolved_project, flags.jobs, frozen)
}

fn bundle_user_intent(
    discovered: &moonbuild_rupes_recta::DiscoveredProject,
    wasm_objects: bool,
) -> BuildRequest {
    discovered
        .local_modules()
        .iter()
        .map(|&module| UserIntent::Bundle {
            module,
            wasm_objects,
        })
        .collect::<Vec<_>>()
        .into()
}
