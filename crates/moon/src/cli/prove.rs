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
use mooncake::cli::AutoSyncFlags;
use std::{
    collections::{BTreeSet, HashSet},
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, bail};
use moonbuild::{
    BuildMeta,
    compile::{BuildRequest, BuildSession, MetadataOutput},
    execution::DiagnosticLevel,
};
use moonbuild_rupes_recta::{
    RunMode, build_lower::prepare_moonc_process, build_plan::ArtifactKey, intent::UserIntent,
    model::BuildTarget,
};
use moonutil::{
    command_output::CommandOutput, constants::PRELUDE_PROOF_FILE, project::PackageDirs,
    resolution::ModuleId, target::TargetBackend, user_log::UserLog,
};
use serde::Deserialize;
use tracing::instrument;

use super::{
    BuildFlags,
    diagnostic::ManifestDiagnostics,
    selection::{
        canonicalize_with_filename, ensure_package_supports_backend, filter_pkg_by_dir,
        package_supports_backend,
    },
};

const MOON_PROVE_PRELUDE_OVERRIDE: &str = "MOON_PROVE_PRELUDE_OVERRIDE";

/// Prove the current package
///
/// Set `MOON_PROVE_PRELUDE_OVERRIDE` to a directory containing
/// `moonbit_builtin_prelude.mlw` to replace the toolchain's proof prelude.
#[derive(Debug, clap::Parser, Clone)]
pub(super) struct ProveSubcommand {
    /// The file-system path to the package or file in package to prove
    #[clap(name = "PATH")]
    pub path: Option<PathBuf>,

    /// Use a user-supplied Why3 configuration file instead of the generated default
    #[clap(long, value_name = "PATH")]
    pub why3_config: Option<PathBuf>,

    #[clap(flatten)]
    pub auto_sync_flags: AutoSyncFlags,

    /// Treat all warnings as errors
    #[clap(long, short)]
    pub deny_warn: bool,

    /// Don't render diagnostics (in raw human-readable format)
    #[clap(long)]
    pub no_render: bool,

    /// Output diagnostics in JSON format
    #[clap(long, conflicts_with = "no_render")]
    pub output_json: bool,

    /// Warn list config
    #[clap(long, allow_hyphen_values = true)]
    pub warn_list: Option<String>,

    /// Set the max number of jobs to run in parallel
    #[clap(short = 'j', long)]
    pub jobs: Option<usize>,

    /// Render no-location diagnostics starting from a certain level
    #[clap(long, value_name = "MIN_LEVEL", default_value = "error")]
    pub render_no_loc: DiagnosticLevel,

    /// Limit the number of rendered diagnostics
    #[clap(long = "diagnostic-limit", value_name = "N")]
    pub diagnostic_limit: Option<usize>,
}

impl ProveSubcommand {
    pub(super) fn to_build_flags(&self) -> BuildFlags {
        BuildFlags {
            deny_warn: self.deny_warn,
            no_render: self.no_render,
            output_json: self.output_json,
            warn_list: self.warn_list.clone(),
            jobs: self.jobs,
            render_no_loc: self.render_no_loc,
            diagnostic_limit: self.diagnostic_limit,
            ..BuildFlags::default()
        }
    }
}

#[instrument(skip_all)]
pub(super) fn run_prove(
    cli: &UniversalFlags,
    cmd: &ProveSubcommand,
    output: &CommandOutput,
) -> anyhow::Result<i32> {
    let user_log = output.user_log();
    let project = cli
        .source_tgt_dir
        .query(cli.workspace_env.clone())?
        .select(user_log)?;
    let module_dir = if cmd.path.is_some() {
        project
            .context()
            .selected_module()
            .map(|module| module.root.clone())
    } else {
        Some(
            project
                .context()
                .selected_module()
                .map(|module| module.root.clone())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "`moon prove` cannot infer a target module in workspace `{}`. Run it from a workspace member or use `moon -C <member> prove ...`.",
                        project.context().root().display(),
                    )
                })?,
        )
    };
    let dirs = project.package_dirs()?;
    let PackageDirs {
        source_dir: project_root,
        target_dir,
        ..
    } = &dirs;
    let build_flags = cmd.to_build_flags();
    let verif_dir = target_dir.join("verif");
    let why3_config_path = cmd
        .why3_config
        .as_deref()
        .map(canonicalize_why3_config)
        .transpose()?;
    let proof_prelude = resolve_proof_prelude()?;
    let generated_why3_config_path = verif_dir.join("why3.conf");

    let path_filter = cmd.path.as_deref();

    let preparation_config = moonbuild::prepare::ProjectPreparationConfig::new(
        cmd.auto_sync_flags.frozen,
        build_flags.enable_coverage,
    )
    .with_jobs(build_flags.jobs)
    .with_features(build_flags.feature_selection());
    let diagnostics = ManifestDiagnostics::rendered(output, Some(&build_flags));
    let discovery = moonbuild::prepare::sync_and_discover_project(
        &preparation_config,
        &dirs,
        user_log,
        &diagnostics,
    );
    let discovered = diagnostics.finish(discovery)?;
    let target_backend =
        super::selection::local_modules_preferred_target(&discovered, user_log).unwrap_or_default();
    let intent = calc_user_intent(
        path_filter,
        module_dir.as_deref(),
        &discovered,
        target_backend,
        user_log,
    )?;
    let configuration = build_flags.configuration(target_backend, RunMode::Prove)?;
    let resolved_project = diagnostics.finish_resolution(
        discovered.resolve_packages(&[configuration.backend]),
        user_log,
    )?;
    // Hold the target lock through both preparation and proof execution.
    let session = BuildSession::new(target_dir, cli.dry_run, user_log)?;

    if !cli.dry_run && why3_config_path.is_none() {
        ensure_why3_config(&generated_why3_config_path)?;
    }

    let compile_config = build_flags.compile_config(
        cli,
        configuration,
        target_dir,
        RunMode::Prove,
        user_log,
        &resolved_project,
    )?;
    let (build_meta, build_graph) = session.plan(
        compile_config,
        intent,
        resolved_project,
        build_flags.jobs,
        cmd.auto_sync_flags.frozen,
    )?;
    let proofs = collect_proof_invocations(
        &build_meta,
        why3_config_path
            .as_deref()
            .unwrap_or(&generated_why3_config_path),
        &proof_prelude,
    );

    let prover = &*moonutil::toolchain::BINARIES.moonc_prove;
    if cli.dry_run {
        output.write_result(|writer| -> std::io::Result<()> {
            crate::dry_run::write_dry_run(writer, &build_graph, project_root)?;
            for proof in &proofs {
                writeln!(
                    writer,
                    "{}",
                    crate::dry_run::format_dry_run_command(
                        Command::new(prover).args(&proof.args),
                        project_root
                    )
                )?;
            }
            Ok(())
        })?;
        return Ok(0);
    }

    let cfg = build_flags.execution_config(&cli.unstable_feature, cli.verbose);
    let result = session.execute(&cfg, build_graph, &[&build_meta], MetadataOutput::Compiler)?;
    if result.return_code_for_success() != 0 {
        return Ok(result.return_code_for_success());
    }

    // Reports describe this invocation, independently of cached preparation artifacts.
    // A proof process that fails before writing its report must not leave an old
    // result for the summary to read.
    for proof in &proofs {
        match std::fs::remove_file(&proof.path) {
            Ok(()) => (),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
            Err(err) => {
                return Err(err).with_context(|| {
                    format!("failed to remove proof report `{}`", proof.path.display())
                });
            }
        }
    }
    let parallelism = moonbuild::execution::resolve_parallelism(cmd.jobs).max(1);
    let package_reports = crate::run::default_rt()?
        .block_on(crate::run::run_with_parallelism(
            proofs.into_iter().map(|proof| async move {
                let report = execute_proof(prover, proof).await;
                Ok::<_, std::convert::Infallible>(report)
            }),
            parallelism,
        ))
        .unwrap();
    let succeeded = package_reports
        .iter()
        .all(|summary| matches!(summary.report, ProofReport::Success { .. }));
    if !cli.quiet && !build_flags.output_json {
        output.write_result(|writer| -> std::io::Result<()> {
            for line in format_prove_summary(project_root, &package_reports) {
                writeln!(writer, "{line}")?;
            }
            Ok(())
        })?;
    }
    Ok(if succeeded { 0 } else { 1 })
}

fn calc_user_intent(
    path_filter: Option<&Path>,
    selected_module_dir: Option<&Path>,
    discovered: &moonbuild_rupes_recta::DiscoveredProject,
    target_backend: TargetBackend,
    user_log: &UserLog,
) -> Result<BuildRequest, anyhow::Error> {
    let directive = moonbuild_rupes_recta::build_plan::InputDirective::default();

    if let Some(path) = path_filter {
        let (dir, _) = canonicalize_with_filename(path)?;
        let pkg = filter_pkg_by_dir(discovered, &dir)?;
        ensure_package_supports_backend(discovered, pkg, target_backend)?;
        let pkg_info = discovered.pkg_dirs.get_package(pkg);
        let intents = pkg_info
            .raw
            .proof_enabled
            .then_some(UserIntent::Prove(pkg))
            .into_iter()
            .collect::<Vec<_>>();
        if !pkg_info.raw.proof_enabled {
            user_log.warn(format!(
                "Package `{}` selected by `{}` is not proof-enabled; skipping `moon prove` for it.",
                pkg_info.fqn,
                path.display(),
            ));
        }
        Ok(BuildRequest::new(intents, directive))
    } else {
        let main_module_id = selected_main_module_id(discovered, selected_module_dir)?;
        let packages = discovered
            .pkg_dirs
            .packages_for_module(main_module_id)
            .ok_or_else(|| anyhow::anyhow!("Cannot find the local module!"))?;
        let intents = packages
            .values()
            .copied()
            .filter(|&pkg| package_supports_backend(discovered, pkg, target_backend))
            .filter(|&pkg| discovered.pkg_dirs.get_package(pkg).raw.proof_enabled)
            .filter(|&pkg| discovered.pkg_dirs.get_package(pkg).has_implementation())
            .map(UserIntent::Prove)
            .collect::<Vec<_>>();
        Ok((intents, directive).into())
    }
}

fn canonicalize_why3_config(path: &Path) -> anyhow::Result<PathBuf> {
    dunce::canonicalize(path)
        .with_context(|| format!("failed to resolve why3 config `{}`", path.display()))
}

fn resolve_proof_prelude() -> anyhow::Result<PathBuf> {
    let Some(override_path) = std::env::var_os(MOON_PROVE_PRELUDE_OVERRIDE) else {
        return Ok(moonutil::toolchain::prelude_proof());
    };
    let override_path = PathBuf::from(override_path);
    let resolved = dunce::canonicalize(&override_path).with_context(|| {
        format!(
            "failed to resolve {MOON_PROVE_PRELUDE_OVERRIDE} path `{}`",
            override_path.display()
        )
    })?;
    if !resolved.is_dir() || !resolved.join(PRELUDE_PROOF_FILE).is_file() {
        bail!(
            "{MOON_PROVE_PRELUDE_OVERRIDE} must point to a directory containing \
             `{PRELUDE_PROOF_FILE}`; `{}` does not",
            resolved.display()
        );
    }
    Ok(resolved)
}

fn selected_main_module_id(
    discovered: &moonbuild_rupes_recta::DiscoveredProject,
    selected_module_dir: Option<&Path>,
) -> anyhow::Result<ModuleId> {
    if let Some(selected_module_dir) = selected_module_dir {
        return discovered
            .local_modules()
            .iter()
            .copied()
            .find(|&module_id| {
                discovered
                    .module_dirs
                    .get(module_id)
                    .is_some_and(|module_dir| module_dir == selected_module_dir)
            })
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Cannot find the local module at `{}`",
                    selected_module_dir.display()
                )
            });
    }

    match discovered.local_modules() {
        &[main_module_id] => Ok(main_module_id),
        _ => bail!("No multiple main modules are supported"),
    }
}

struct SolverSpec {
    name: &'static str,
    binary: &'static str,
    env_var: &'static str,
}

/// Supported solvers in alphabetical order (controls `[partial_prover]` section ordering).
const SOLVER_SPECS: &[SolverSpec] = &[
    SolverSpec {
        name: "Alt-Ergo",
        binary: "alt-ergo",
        env_var: "ALTERGOPATH",
    },
    SolverSpec {
        name: "CVC5",
        binary: "cvc5",
        env_var: "CVC5PATH",
    },
    SolverSpec {
        name: "Z3",
        binary: "z3",
        env_var: "Z3PATH",
    },
];

/// Priority order for strategy lines (differs from alphabetical).
const STRATEGY_ORDER: &[&str] = &["Alt-Ergo", "Z3", "CVC5"];

#[derive(Debug)]
struct DetectedSolver {
    name: &'static str,
    path: String,
    version: String,
}

fn ensure_why3_config(path: &Path) -> anyhow::Result<()> {
    // Why3 is embedded in `moonc`, while its data files are shipped separately
    // in the toolchain. Record their locations in the generated config instead
    // of relying on process-wide WHY3DATA and WHY3LIB environment variables.
    let why3_data = moonutil::toolchain::why3_datadir();
    let why3_lib = moonutil::toolchain::why3_libdir();
    let main_config = generate_why3_main_config(&why3_data, &why3_lib);

    if std::fs::read_to_string(path).is_ok_and(|config| config.starts_with(&main_config)) {
        return Ok(());
    }

    let solvers = detect_solvers()?;

    let parent = path
        .parent()
        .context("why3 config path must have a parent directory")?;
    std::fs::create_dir_all(parent).with_context(|| {
        format!(
            "failed to create verification output directory `{}`",
            parent.display()
        )
    })?;

    let config = generate_why3_config(&solvers, &why3_data, &why3_lib);

    std::fs::write(path, config)
        .with_context(|| format!("failed to write why3 config to `{}`", path.display()))?;
    Ok(())
}

fn detect_solvers() -> anyhow::Result<Vec<DetectedSolver>> {
    let solvers: Vec<DetectedSolver> = SOLVER_SPECS.iter().filter_map(try_detect_solver).collect();

    if solvers.is_empty() {
        bail!(
            "failed to locate any SMT solver for `moon prove`: \
             searched for `alt-ergo`, `cvc5`, `z3` in PATH. \
             You can also set ALTERGOPATH, CVC5PATH, or Z3PATH. \
             Install at least one of: Alt-Ergo, CVC5, Z3."
        );
    }

    Ok(solvers)
}

fn try_detect_solver(spec: &SolverSpec) -> Option<DetectedSolver> {
    let path = which::which(spec.binary).ok().or_else(|| {
        std::env::var_os(spec.env_var)
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
    })?;
    let path_str = path.to_string_lossy().into_owned();

    let output = std::process::Command::new(&path)
        .arg("--version")
        .output()
        .ok()?;
    if !output.status.success() {
        tracing::warn!(
            "{} at `{}`: `--version` exited with status {}",
            spec.name,
            path_str,
            output.status
        );
        return None;
    }

    let stdout = String::from_utf8(output.stdout).ok()?;
    let version = parse_solver_version(&stdout)?;

    Some(DetectedSolver {
        name: spec.name,
        path: path_str,
        version: version.to_string(),
    })
}

fn normalize_why3_config_path(s: &str) -> String {
    // Why3 configuration strings treat backslashes as escapes. Emit paths with
    // `/` separators consistently so Windows paths do not need double escaping.
    s.replace('\\', "/")
}

fn generate_why3_main_config(datadir: &Path, libdir: &Path) -> String {
    format!(
        "[main]\n\
         magic = 14\n\
         datadir = \"{}\"\n\
         libdir = \"{}\"\n\
         memlimit = 1000\n\
         running_provers_max = 16\n\
         timelimit = 5.000000\n",
        normalize_why3_config_path(&datadir.to_string_lossy()),
        normalize_why3_config_path(&libdir.to_string_lossy()),
    )
}

fn generate_why3_config(solvers: &[DetectedSolver], datadir: &Path, libdir: &Path) -> String {
    let mut config = generate_why3_main_config(datadir, libdir);

    for solver in solvers {
        config.push_str(&format!(
            "\n[partial_prover]\n\
             name = \"{}\"\n\
             path = \"{}\"\n\
             version = \"{}\"\n",
            solver.name,
            normalize_why3_config_path(&solver.path),
            solver.version,
        ));
    }

    let strategy = generate_strategy(solvers);
    config.push_str(&format!(
        "\n[strategy]\n\
         code = \"start:\n\
         {strategy}\
         \"\n\
         desc = \"Automatic@ run@ of@ provers@ and@ most@ useful@ transformations\"\n\
         name = \"MoonBit_Auto\"\n\
         shortcut = \"4\"\n",
    ));

    config
}

fn generate_strategy(solvers: &[DetectedSolver]) -> String {
    // Order solvers by STRATEGY_ORDER, filtering to those actually detected.
    let ordered: Vec<&DetectedSolver> = STRATEGY_ORDER
        .iter()
        .filter_map(|&name| solvers.iter().find(|s| s.name == name))
        .collect();

    let solver_ref = |s: &DetectedSolver| format!("{},{}", s.name, s.version);
    let parallel_prover_line = |time_limit: &str, step_limit: u32| {
        let mut calls = ordered
            .iter()
            .map(|s| format!("{} {time_limit} {step_limit}", solver_ref(s)));
        let Some(first) = calls.next() else {
            return String::new();
        };

        let mut line = format!("c {first}");
        for call in calls {
            line.push_str(" | ");
            line.push_str(&call);
        }
        line
    };
    let mut strategy = String::new();

    // Stage 1: Quick sequential attempts (0.2s, 1000 steps)
    for s in &ordered {
        strategy.push_str(&format!("c {} .2 1000\n", solver_ref(s)));
    }

    // Stage 2: Parallel medium attempts (1s, 1000 steps)
    strategy.push_str(&parallel_prover_line("1", 1000));
    strategy.push('\n');

    // Stage 3: Transformations
    strategy.push_str("t compute_specified start\n");
    strategy.push_str("t split_vc start\n");

    // Stage 4: Parallel long attempts (2s, 4000 steps)
    strategy.push_str(&parallel_prover_line("2", 4000));
    strategy.push('\n');

    strategy
}

fn parse_solver_version(stdout: &str) -> Option<&str> {
    stdout
        .split_whitespace()
        .map(|token| token.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.'))
        .map(|token| {
            token
                .strip_prefix('v')
                .or(token.strip_prefix('V'))
                .unwrap_or(token)
        })
        .find(|token| {
            !token.is_empty()
                && token.chars().next().is_some_and(|c| c.is_ascii_digit())
                && token.chars().all(|c| c.is_ascii_digit() || c == '.')
        })
}

#[derive(Debug)]
struct ProofInvocation {
    package: String,
    whyml_path: PathBuf,
    path: PathBuf,
    args: Vec<OsString>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
enum ProofReport {
    Success {
        summary: ProofReportSummary,
    },
    ProofFailure {
        summary: ProofReportSummary,
        #[serde(default)]
        failures: Vec<serde_json::Value>,
    },
    HarnessError {
        message: String,
    },
}

#[derive(Debug, Default, Clone, Deserialize)]
struct ProofReportSummary {
    valid: u64,
    invalid: u64,
    timeout: u64,
    oom: u64,
    step_limit: u64,
    unknown: u64,
    failure: u64,
}

impl ProofReportSummary {
    fn add_assign(&mut self, other: &Self) {
        self.valid += other.valid;
        self.invalid += other.invalid;
        self.timeout += other.timeout;
        self.oom += other.oom;
        self.step_limit += other.step_limit;
        self.unknown += other.unknown;
        self.failure += other.failure;
    }
}

fn collect_proof_invocations(
    build_meta: &BuildMeta,
    why3_config: &Path,
    proof_prelude: &Path,
) -> Vec<ProofInvocation> {
    let packages = &build_meta.resolved_project.pkg_dirs;
    let relations = &build_meta.resolved_project.package_relations[&build_meta.target_backend()];
    let layout = build_meta.artifact_paths().target_layout();
    let mut proofs = Vec::new();
    for (artifact, paths) in &build_meta.artifacts {
        let ArtifactKey::ProofWhyml {
            package,
            target_kind,
        } = artifact
        else {
            continue;
        };
        let target = package.build_target(*target_kind);
        let whyml_path = paths
            .first()
            .expect("proof preparation produces one WhyML file")
            .clone();
        let path = layout.prove_report_path(packages, &target);
        // WhyML imports can reach transitive dependencies. Stdlib interfaces
        // injected from the toolchain have no locally emitted proof modules.
        let mut visited = HashSet::<BuildTarget>::new();
        let mut pending = vec![target];
        let mut loadpaths = BTreeSet::from([proof_prelude.to_path_buf()]);
        while let Some(current) = pending.pop() {
            if !visited.insert(current) {
                continue;
            }
            for dep in relations
                .dep_graph
                .neighbors_directed(current, petgraph::Direction::Outgoing)
            {
                if packages.is_stdlib_package(dep.package) {
                    continue;
                }
                loadpaths.insert(layout.verif_package_dir(packages, &dep));
                pending.push(dep);
            }
        }
        let args = prove_whyml_args(&whyml_path, &path, why3_config, loadpaths);
        proofs.push(ProofInvocation {
            package: packages.get_package(*package).fqn.to_string(),
            whyml_path,
            path,
            args,
        });
    }
    proofs.sort_by(|a, b| a.package.cmp(&b.package));
    proofs
}

fn prove_whyml_args(
    whyml: &Path,
    report: &Path,
    why3_config: &Path,
    loadpaths: impl IntoIterator<Item = PathBuf>,
) -> Vec<OsString> {
    let mut args = vec![
        "-prove-whyml".into(),
        whyml.into(),
        "-proof-report-output-path".into(),
        report.into(),
        "-why3-config".into(),
        why3_config.into(),
    ];
    for path in loadpaths {
        args.extend(["-why3-loadpath".into(), path.into_os_string()]);
    }
    args
}

async fn execute_proof(prover: &Path, proof: ProofInvocation) -> PackageProofSummary {
    let result = async {
        anyhow::ensure!(
            !crate::run::shutdown_requested(),
            "proof execution interrupted"
        );
        let (command, response_file) = prepare_moonc_process(prover, &proof.args, &proof.path)?;
        if let Some(file) = response_file {
            std::fs::write(&file.path, file.content).with_context(|| {
                format!(
                    "failed to write proof response file `{}`",
                    file.path.display()
                )
            })?;
        }
        let status = crate::run::run(command, &mut [], &mut [], tokio::io::stderr()).await?;
        let content = std::fs::read_to_string(&proof.path)
            .with_context(|| format!("failed to read proof report for `{}`", proof.package))?;
        let report: ProofReport = serde_json::from_str(&content)
            .with_context(|| format!("failed to parse proof report for `{}`", proof.package))?;
        anyhow::ensure!(
            status.success() == matches!(report, ProofReport::Success { .. }),
            "proof process exited with {status}, inconsistent with its report for `{}`",
            proof.package
        );
        Ok::<_, anyhow::Error>(report)
    }
    .await;
    let report = result.unwrap_or_else(|error| ProofReport::HarnessError {
        message: format!("{error:#}"),
    });
    PackageProofSummary {
        package: proof.package,
        whyml_path: proof.whyml_path,
        report_path: proof.path,
        report,
    }
}

#[derive(Debug)]
struct PackageProofSummary {
    package: String,
    whyml_path: PathBuf,
    report_path: PathBuf,
    report: ProofReport,
}

fn format_prove_summary(
    workspace_root: &Path,
    package_reports: &[PackageProofSummary],
) -> Vec<String> {
    if package_reports.is_empty() {
        return Vec::new();
    }

    let mut total = ProofReportSummary::default();
    let mut succeeded = 0usize;

    for summary in package_reports {
        match &summary.report {
            ProofReport::Success { summary } => {
                total.add_assign(summary);
                succeeded += 1;
            }
            ProofReport::ProofFailure { summary, .. } => total.add_assign(summary),
            ProofReport::HarnessError { .. } => (),
        }
    }

    let mut lines = Vec::new();
    for (index, summary) in package_reports.iter().enumerate() {
        if index > 0 {
            lines.push(String::new());
        }
        lines.push(summary.package.to_string());
        match &summary.report {
            ProofReport::Success { summary } => {
                lines.push(format!("  Succeeded: {} goals proved", summary.valid))
            }
            ProofReport::ProofFailure {
                summary: counts,
                failures,
            } => {
                lines.push(format!("  Failed: {}", format_goal_counts(counts)));
                lines.push(format!(
                    "  WhyML: {}",
                    display_path(workspace_root, &summary.whyml_path)
                ));
                lines.push(format!(
                    "  Report: {}",
                    display_path(workspace_root, &summary.report_path)
                ));
                if !failures.is_empty() {
                    lines.push(format!("  Failed goals: {}", failures.len()));
                }
            }
            ProofReport::HarnessError { message } => lines.push(format!("  Failed: {message}")),
        }
    }

    lines.push(String::new());
    lines.push("Summary:".to_string());
    lines.push(format!(
        "  {} of {} packages proved",
        succeeded,
        package_reports.len()
    ));
    lines.push(format!("  {}", format_goal_counts(&total)));
    lines
}

fn format_goal_counts(summary: &ProofReportSummary) -> String {
    let mut parts = vec![format!("{} goals proved", summary.valid)];
    if summary.invalid > 0 {
        parts.push(format!("{} invalid", summary.invalid));
    }
    if summary.timeout > 0 {
        parts.push(format!("{} timeout", summary.timeout));
    }
    if summary.oom > 0 {
        parts.push(format!("{} oom", summary.oom));
    }
    if summary.step_limit > 0 {
        parts.push(format!("{} step_limit", summary.step_limit));
    }
    if summary.unknown > 0 {
        parts.push(format!("{} unknown", summary.unknown));
    }
    if summary.failure > 0 {
        parts.push(format!("{} failure", summary.failure));
    }
    parts.join(", ")
}

fn display_path(workspace_root: &Path, path: &Path) -> String {
    path.strip_prefix(workspace_root)
        .unwrap_or(path)
        .display()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn moon_prove_resolves_the_last_loadpath_in_a_response_file() {
        if std::env::var_os("VERIFICATION_TESTS").is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let whyml_path = dir.path().join("reader.mlw");
        std::fs::write(
            &whyml_path,
            r#"module Reader
  use tail_marker.Marker as Tail
  goal reflexive: forall x: Tail.witness. x = x
end
"#,
        )
        .unwrap();
        let config = dir.path().join("why3.conf");
        ensure_why3_config(&config).unwrap();
        let path = dir.path().join("reader.proof.json");
        // These 400 directory names alone exceed the Windows command-line limit.
        // Only the last directory supplies the type used by the proof goal.
        let loadpaths: Vec<_> = (0..400)
            .map(|i| dir.path().join(format!("load path {i:080}")))
            .collect();
        for path in &loadpaths {
            std::fs::create_dir(path).unwrap();
        }
        let tail = loadpaths.last().unwrap();
        std::fs::write(
            tail.join("tail_marker.mlw"),
            "module Marker\n type witness\nend\n",
        )
        .unwrap();
        let args = prove_whyml_args(&whyml_path, &path, &config, loadpaths);

        let rsp = path.with_added_extension("rsp");
        let result = execute_proof(
            &moonutil::toolchain::BINARIES.moonc_prove,
            ProofInvocation {
                package: "reader".into(),
                whyml_path,
                path,
                args,
            },
        )
        .await;
        assert!(
            matches!(&result.report, ProofReport::Success { summary } if summary.valid == 1),
            "{result:?}"
        );
        assert!(rsp.is_file());
    }

    #[cfg(unix)]
    #[test]
    fn execution_errors_count_as_failed_packages() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let summary =
            r#"{"valid":1,"invalid":0,"timeout":0,"oom":0,"step_limit":0,"unknown":0,"failure":0}"#;
        let success = format!(r#"{{"result":"success","summary":{summary}}}"#);
        for (content, exit_code, expected_error) in [
            (None, "0", "failed to read proof report"),
            (Some("invalid JSON"), "0", "failed to parse proof report"),
            (Some(success.as_str()), "1", "inconsistent with its report"),
        ] {
            let path = dir.path().join("proof.json");
            if let Some(content) = content {
                std::fs::write(&path, content).unwrap();
            }
            let failed = rt.block_on(execute_proof(
                Path::new("sh"),
                ProofInvocation {
                    package: "failed".into(),
                    whyml_path: dir.path().join("failed.mlw"),
                    path,
                    args: vec!["-c".into(), format!("exit {exit_code}").into()],
                },
            ));
            let ProofReport::HarnessError { message } = &failed.report else {
                panic!("missing failure: {failed:?}")
            };
            assert!(message.contains(expected_error), "{message}");
            let reports = [
                failed,
                PackageProofSummary {
                    package: "passed".into(),
                    whyml_path: dir.path().join("passed.mlw"),
                    report_path: dir.path().join("passed.json"),
                    report: serde_json::from_str(&success).unwrap(),
                },
            ];
            assert!(
                format_prove_summary(dir.path(), &reports)
                    .iter()
                    .any(|line| line == "  1 of 2 packages proved")
            );
        }
    }

    #[test]
    fn test_parse_solver_version_z3() {
        assert_eq!(
            parse_solver_version("Z3 version 4.15.3 - 64 bit"),
            Some("4.15.3")
        );
    }

    #[test]
    fn test_parse_solver_version_alt_ergo() {
        assert_eq!(parse_solver_version("v2.6.2"), Some("2.6.2"));
    }

    #[test]
    fn test_parse_solver_version_cvc5() {
        assert_eq!(
            parse_solver_version("This is cvc5 version 1.3.1\ncompiled with GCC"),
            Some("1.3.1")
        );
    }

    #[test]
    fn test_parse_solver_version_empty() {
        assert_eq!(parse_solver_version(""), None);
    }

    #[test]
    fn test_parse_solver_version_no_version() {
        assert_eq!(parse_solver_version("no version here"), None);
    }

    fn make_solver(name: &'static str, path: &str, version: &str) -> DetectedSolver {
        DetectedSolver {
            name,
            path: path.to_string(),
            version: version.to_string(),
        }
    }

    fn generate_config(solvers: &[DetectedSolver]) -> String {
        generate_why3_config(
            solvers,
            Path::new("/moon/share/why3"),
            Path::new("/moon/lib/why3"),
        )
    }

    #[test]
    fn test_generate_strategy_single_solver() {
        let solvers = vec![make_solver("Z3", "/usr/bin/z3", "4.15.3")];
        let strategy = generate_strategy(&solvers);
        assert_eq!(
            strategy,
            "c Z3,4.15.3 .2 1000\n\
             c Z3,4.15.3 1 1000\n\
             t compute_specified start\n\
             t split_vc start\n\
             c Z3,4.15.3 2 4000\n"
        );
    }

    #[test]
    fn test_generate_strategy_two_solvers() {
        let solvers = vec![
            make_solver("CVC5", "/usr/bin/cvc5", "1.3.1"),
            make_solver("Z3", "/usr/bin/z3", "4.15.3"),
        ];
        let strategy = generate_strategy(&solvers);
        assert_eq!(
            strategy,
            "c Z3,4.15.3 .2 1000\n\
             c CVC5,1.3.1 .2 1000\n\
             c Z3,4.15.3 1 1000 | CVC5,1.3.1 1 1000\n\
             t compute_specified start\n\
             t split_vc start\n\
             c Z3,4.15.3 2 4000 | CVC5,1.3.1 2 4000\n"
        );
    }

    #[test]
    fn test_generate_strategy_all_solvers() {
        let solvers = vec![
            make_solver("Alt-Ergo", "/usr/bin/alt-ergo", "2.6.2"),
            make_solver("CVC5", "/usr/bin/cvc5", "1.3.1"),
            make_solver("Z3", "/usr/bin/z3", "4.15.3"),
        ];
        let strategy = generate_strategy(&solvers);
        assert_eq!(
            strategy,
            "c Alt-Ergo,2.6.2 .2 1000\n\
             c Z3,4.15.3 .2 1000\n\
             c CVC5,1.3.1 .2 1000\n\
             c Alt-Ergo,2.6.2 1 1000 | Z3,4.15.3 1 1000 | CVC5,1.3.1 1 1000\n\
             t compute_specified start\n\
             t split_vc start\n\
             c Alt-Ergo,2.6.2 2 4000 | Z3,4.15.3 2 4000 | CVC5,1.3.1 2 4000\n"
        );
    }

    #[test]
    fn test_generate_config_single_solver() {
        let solvers = vec![make_solver("Z3", "/usr/bin/z3", "4.15.3")];
        let config = generate_config(&solvers);
        assert!(config.contains("datadir = \"/moon/share/why3\""));
        assert!(config.contains("libdir = \"/moon/lib/why3\""));
        assert!(config.contains("[partial_prover]\nname = \"Z3\""));
        assert!(config.contains("name = \"MoonBit_Auto\""));
        assert!(!config.contains("Alt-Ergo"));
    }

    #[test]
    fn test_generate_config_normalizes_windows_paths() {
        let solvers = vec![make_solver("Z3", r"C:\Users\guest\bin\z3.exe", "4.16.0")];
        let config = generate_why3_config(
            &solvers,
            Path::new(r"C:\Users\guest\.moon\share\why3"),
            Path::new(r"C:\Users\guest\.moon\lib\why3"),
        );
        assert!(config.contains(r#"datadir = "C:/Users/guest/.moon/share/why3""#));
        assert!(config.contains(r#"libdir = "C:/Users/guest/.moon/lib/why3""#));
        assert!(config.contains(r#"path = "C:/Users/guest/bin/z3.exe""#));
    }

    #[test]
    fn test_generate_config_all_solvers() {
        let solvers = vec![
            make_solver("Alt-Ergo", "/usr/bin/alt-ergo", "2.6.2"),
            make_solver("CVC5", "/usr/bin/cvc5", "1.3.1"),
            make_solver("Z3", "/usr/bin/z3", "4.15.3"),
        ];
        let config = generate_config(&solvers);
        // All partial_prover sections present in alphabetical order
        let alt_ergo_pos = config.find("name = \"Alt-Ergo\"").unwrap();
        let cvc5_pos = config.find("name = \"CVC5\"").unwrap();
        let z3_pos = config.find("name = \"Z3\"").unwrap();
        assert!(alt_ergo_pos < cvc5_pos);
        assert!(cvc5_pos < z3_pos);
    }
}
