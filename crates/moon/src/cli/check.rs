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

//! Workflow overview for `moon check`:
//!
//! 1. Parse the CLI selector (`PATH`, `-p`, or whole workspace).
//! 2. Before package resolution, select the packages and backend(s) to check:
//!    - explicit `--target` keeps one backend;
//!    - otherwise local packages are grouped by
//!      `module preferred -> workspace preferred -> default backend`.
//! 3. `plan_check_rr_from_discovered` resolves packages and turns those backend
//!    selections into an ordered list of single-backend RR plans.
//! 4. `plan_check_rr_for_selection` plans exactly one backend group from its
//!    selected packages; it does not reinterpret the CLI selector.
//!    Each plan also generates `.mbti` interfaces for the checked local
//!    packages whose preferred backend is the planned backend, unless
//!    `--no-mbti` or `--patch-file` is given.
//! 5. The command layer composes those plans into one executor graph. Project
//!    checks without a selector publish `packages.json` and `index.json`;
//!    focused checks leave
//!    it untouched.
//! 6. After a successful check, generated interfaces that differ from the
//!    package's `pkg.generated.mbti` are copied over it.
//!
use crate::cli::UniversalFlags;
use crate::cli::diagnostic::{CommandDiagnostics, ManifestDiagnostics, ManifestErrorPolicy};
use crate::cli::target::lower_surface_targets;
use anyhow::Context;
use log::LevelFilter;
use moonbuild::BuildMeta;
use moonbuild::compile::{BuildRequest, BuildSession, MetadataOutput};
use moonbuild::execution::{ActionFailureKind, BuildInput};
use moonbuild_rupes_recta::BuildConfiguration;
use moonbuild_rupes_recta::RunMode;
use moonbuild_rupes_recta::execution_plan::ActionOutputKind;
use moonbuild_rupes_recta::intent::UserIntent;
use moonbuild_rupes_recta::model::PackageId;
use mooncake::cli::AutoSyncFlags;
use moonutil::command_output::CommandOutput;
use moonutil::constants::WATCH_MODE_DIR;
use moonutil::diagnostic::{DiagnosticReporter, ManifestWarning};
use moonutil::project::{PackageDirs, ProjectProbe};
use moonutil::target::TargetBackend;
use moonutil::user_log::{UserLog, UserLogCapture, UserLogEntry, UserLogEntryLevel};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use tracing::instrument;

use super::selection::{
    TargetPackageGroup, canonicalize_with_filename, ensure_package_supports_backend,
    ensure_packages_support_backend, filter_pkg_by_dir, format_supported_backends,
    group_packages_by_preferred_backend, package_supports_backend,
    preferred_target_backend_for_package, select_packages, select_supported_packages,
};
use crate::watch::prebuild_output::{PrebuildWatchPaths, rr_get_prebuild_watch_paths};
use crate::watch::{WatchOutput, watching};

use super::BuildFlags;
use super::invocation::{JsonCommand, JsonCommandOutcome};

const CHECK_JSON_ERROR_EXIT_CODE: i32 = -1;

#[derive(Debug, Serialize)]
struct MoonMessage {
    #[serde(rename = "$message_type")]
    message_type: &'static str,
    level: UserLogEntryLevel,
    message: String,
}

impl From<UserLogEntry> for MoonMessage {
    fn from(entry: UserLogEntry) -> Self {
        Self {
            message_type: "moon",
            level: entry.level,
            message: entry.message,
        }
    }
}

#[derive(Debug, Default, Serialize)]
struct CheckJsonSummary {
    tasks_executed: Option<usize>,
    moon_errors: usize,
    moon_warnings: usize,
    diagnostic_errors: usize,
    diagnostic_warnings: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    hidden_diagnostic_errors: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hidden_diagnostic_warnings: Option<usize>,
}

#[derive(Debug, Serialize)]
struct CheckJsonReport {
    version: u32,
    status: &'static str,
    diagnostics: Vec<serde_json::Value>,
    messages: Vec<MoonMessage>,
    summary: CheckJsonSummary,
}

#[derive(Default)]
struct CheckJsonAccumulator {
    manifest_diagnostics: Vec<CollectedManifestDiagnostic>,
    diagnostics: Vec<moonbuild::execution::JsonBuildDiagnostic>,
    /// Source collection is enabled only for consumers that may edit files.
    /// Empty selectors allow all local packages; a file selector allows only that file.
    source_selection: Option<Vec<PathBuf>>,
    editable_sources: EditableSources,
    execution_failed: bool,
    messages: Vec<MoonMessage>,
    tasks_executed: Option<usize>,
    build_failed: bool,
    diagnostic_errors: usize,
    diagnostic_warnings: usize,
    hidden_diagnostic_errors: usize,
    hidden_diagnostic_warnings: usize,
}

impl CheckJsonAccumulator {
    fn append_build(&mut self, result: moonbuild::execution::JsonBuildOutput, user_log: &UserLog) {
        let successful = result.successful();
        self.execution_failed |= (!successful && result.action_failures.is_empty())
            || result.action_failures.iter().any(|failure| {
                failure.kind == ActionFailureKind::Interrupted
                    || failure.output_kind == ActionOutputKind::Tool
                    || !failure.has_error_diagnostics
            });
        self.diagnostics.extend(result.diagnostics);
        self.diagnostic_errors += result.n_errors;
        self.diagnostic_warnings += result.n_warnings;
        self.hidden_diagnostic_errors += result.hidden_errors;
        self.hidden_diagnostic_warnings += result.hidden_warnings;
        self.tasks_executed = if successful && !self.build_failed {
            Some(self.tasks_executed.unwrap_or_default() + result.n_tasks_executed.unwrap())
        } else {
            None
        };
        self.build_failed |= !successful;

        for error in result.action_errors {
            user_log.error(error);
        }
        for command in result.failed_commands {
            user_log.info(format!("Failed command: {command}"));
        }
        for message in result.non_diagnostic_output {
            if successful {
                user_log.info(message);
            } else {
                user_log.error(message);
            }
        }
    }

    /// Collect the editable subset of planned compiler inputs. Checking a
    /// dependency does not authorize edits to it.
    fn record_editable_sources(&mut self, build_metas: &[BuildMeta], build_input: &BuildInput) {
        let Some(selection) = &self.source_selection else {
            return;
        };
        let local_packages = build_metas
            .iter()
            .flat_map(|meta| {
                let resolved = &meta.resolved_project;
                resolved.local_modules().iter().flat_map(|&module| {
                    resolved
                        .pkg_dirs
                        .packages_for_module(module)
                        .into_iter()
                        .flat_map(|packages| packages.values())
                        .map(|&package| resolved.pkg_dirs.get_package(package))
                })
            })
            .collect::<Vec<_>>();
        // A rule may write into another package. Declarations still exclude
        // existing outputs when generation is disabled or not scheduled.
        let generated = local_packages
            .iter()
            .flat_map(|package| package.prebuild_output_paths())
            .flat_map(|path| {
                let canonical = std::fs::canonicalize(&path).ok();
                std::iter::once(path).chain(canonical)
            })
            .collect::<HashSet<_>>();
        for package in &local_packages {
            let path = package.root_path.join(moonutil::constants::MOON_PKG);
            if (selection.is_empty()
                || selection
                    .iter()
                    .any(|s| dunce::simplified(s) == dunce::simplified(&package.root_path)))
                && !generated.contains(&path)
            {
                self.editable_sources
                    .entry(dunce::simplified(&path).to_owned())
                    .or_default()
                    .insert(FixOrigin::Manifest);
            }
        }
        let editable = local_packages
            .iter()
            .flat_map(|package| {
                package
                    .source_files
                    .iter()
                    .chain(&package.mbt_md_files)
                    .filter(|path| {
                        !generated.contains(*path)
                            && (generated.is_empty()
                                || !std::fs::canonicalize(path)
                                    .is_ok_and(|canonical| generated.contains(&canonical)))
                            && (selection.is_empty()
                                || selection.iter().any(|selected| {
                                    let selected = dunce::simplified(selected);
                                    selected == dunce::simplified(&package.root_path)
                                        || selected == dunce::simplified(path)
                                }))
                    })
            })
            .collect::<HashSet<_>>();
        let plan = build_input.execution_plan();
        for id in plan.action_ids() {
            let action = plan.action(id);
            if action.output_kind() != ActionOutputKind::Compiler {
                continue;
            }
            for input in action.inputs() {
                if editable.contains(input) {
                    self.editable_sources
                        .entry(dunce::simplified(input).to_owned())
                        .or_default()
                        .insert(FixOrigin::Compiler(build_input.action_backend(id)));
                }
            }
        }
    }

    fn error(&mut self, error: impl std::fmt::Display) {
        self.messages.push(MoonMessage {
            message_type: "moon",
            level: UserLogEntryLevel::Error,
            message: error.to_string(),
        });
    }
}

struct CheckJsonOutcome {
    exit_code: i32,
    accumulator: CheckJsonAccumulator,
}

impl CheckJsonOutcome {
    fn from_error(exit_code: i32, error: impl std::fmt::Display) -> Self {
        let mut accumulator = CheckJsonAccumulator::default();
        accumulator.error(error);
        Self {
            exit_code,
            accumulator,
        }
    }

    fn exit_code(&self) -> i32 {
        self.exit_code
    }
}

#[derive(Debug)]
struct CheckJsonCommand {
    command: CheckSubcommand,
}

pub(super) fn json_command(command: CheckSubcommand) -> Box<dyn JsonCommand> {
    Box::new(CheckJsonCommand { command })
}

impl JsonCommand for CheckJsonCommand {
    fn run(&self, flags: &UniversalFlags, output: &CommandOutput) -> JsonCommandOutcome {
        check_json_outcome(run_check_json(flags, &self.command, output))
    }

    fn bootstrap_error(&self, message: String) -> JsonCommandOutcome {
        check_json_outcome(CheckJsonOutcome::from_error(
            CHECK_JSON_ERROR_EXIT_CODE,
            message,
        ))
    }
}

fn check_json_outcome(outcome: CheckJsonOutcome) -> JsonCommandOutcome {
    let exit_code = outcome.exit_code();
    JsonCommandOutcome::new(exit_code, move |output, capture| {
        write_check_json(output, capture, outcome)
    })
}

/// Check the current package, but don't build object files
///
/// A successful check also updates `pkg.generated.mbti` of the checked local
/// packages whose preferred backend is checked, as `moon info` does. Pass
/// `--no-mbti` to skip this.
#[derive(Debug, clap::Parser, Clone)]
#[clap(group = clap::ArgGroup::new("package_selector").multiple(false))]
pub(super) struct CheckSubcommand {
    #[clap(flatten)]
    pub build_flags: BuildFlags,

    #[clap(flatten)]
    pub auto_sync_flags: AutoSyncFlags,

    /// Monitor the file system and automatically check files
    #[clap(long, short)]
    pub watch: bool,

    /// Legacy package directory path relative to the module source root (`source` in `moon.mod.json`)
    //
    // This selects a package directory under the module source root, not an arbitrary
    // filesystem path. Use positional `PATH` for filesystem paths.
    // TODO: Unify the `-p` flag to specifying package name, see #1139
    #[clap(
        long,
        short_alias = 'p',
        value_name = "PACKAGE_DIR",
        hide = true,
        group = "package_selector"
    )]
    pub package_path: Option<PathBuf>,

    /// The patch file to check. Only valid when the selector resolves to a single package.
    #[clap(long, requires = "package_selector")]
    pub patch_file: Option<PathBuf>,

    /// Whether to explain the error code with details.
    #[clap(long)]
    pub explain: bool,

    /// Filesystem path to a package directory, `.mbt` / `.mbt.md` selector, or standalone `.mbtx` file
    #[clap(conflicts_with = "watch", name = "PATH", group = "package_selector")]
    pub path: Vec<PathBuf>,

    /// Check whether the code is properly formatted
    #[clap(long)]
    pub fmt: bool,

    /// Output one complete JSON result to stdout
    #[clap(long)]
    pub json: bool,

    /// Do not update `pkg.generated.mbti` files of the checked packages
    #[clap(long)]
    pub no_mbti: bool,
}

fn write_check_json(
    output: &CommandOutput,
    capture: &UserLogCapture,
    mut outcome: CheckJsonOutcome,
) -> anyhow::Result<()> {
    let acc = &outcome.accumulator;
    if acc.hidden_diagnostic_errors != 0 || acc.hidden_diagnostic_warnings != 0 {
        output.user_log().warn(format!("diagnostic output limited by --diagnostic-limit: {} errors and {} warnings were not displayed.", acc.hidden_diagnostic_errors, acc.hidden_diagnostic_warnings));
    }
    let mut captured_messages = capture
        .take()
        .into_iter()
        .map(MoonMessage::from)
        .collect::<Vec<_>>();
    captured_messages.append(&mut outcome.accumulator.messages);
    let moon_errors = captured_messages
        .iter()
        .filter(|message| matches!(message.level, UserLogEntryLevel::Error))
        .count();
    let moon_warnings = captured_messages
        .iter()
        .filter(|message| matches!(message.level, UserLogEntryLevel::Warning))
        .count();
    let report = CheckJsonReport {
        version: 1,
        status: if outcome.exit_code == 0 {
            "success"
        } else {
            "failure"
        },
        diagnostics: outcome
            .accumulator
            .diagnostics
            .into_iter()
            .map(project_check_json_diagnostic)
            .collect(),
        messages: captured_messages,
        summary: CheckJsonSummary {
            tasks_executed: outcome.accumulator.tasks_executed,
            moon_errors,
            moon_warnings,
            diagnostic_errors: outcome.accumulator.diagnostic_errors,
            diagnostic_warnings: outcome.accumulator.diagnostic_warnings,
            hidden_diagnostic_errors: (outcome.accumulator.hidden_diagnostic_errors != 0)
                .then_some(outcome.accumulator.hidden_diagnostic_errors),
            hidden_diagnostic_warnings: (outcome.accumulator.hidden_diagnostic_warnings != 0)
                .then_some(outcome.accumulator.hidden_diagnostic_warnings),
        },
    };
    output.write_result(|writer| -> anyhow::Result<()> {
        serde_json::to_writer(&mut *writer, &report)?;
        writeln!(writer)?;
        Ok(())
    })
}

/// A Moonc diagnostic as `moon check --json` reports it: the compiler's
/// object with the backend of the action that emitted it.
fn project_check_json_diagnostic(
    diagnostic: moonbuild::execution::JsonBuildDiagnostic,
) -> serde_json::Value {
    let mut value = diagnostic.value;
    if let Some(target_backend) = diagnostic.target_backend {
        value
            .as_object_mut()
            .expect("Moonc diagnostic should be a JSON object")
            .insert(
                "target_backend".to_string(),
                serde_json::Value::String(target_backend.to_flag().to_string()),
            );
    }
    value
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum FixOrigin {
    Compiler(Option<TargetBackend>),
    Manifest,
}
/// Each editable file and the origins that must agree on its proposed edits.
pub(super) type EditableSources = BTreeMap<PathBuf, BTreeSet<FixOrigin>>;

pub(super) struct CollectedManifestDiagnostic {
    pub diagnostic: moonbuild::execution::JsonBuildDiagnostic,
    /// Fixes can depend on another declaration, such as the package kind.
    pub original: Option<(PathBuf, std::sync::Arc<String>)>,
}

/// The structured result of one check, for commands that consume its
/// diagnostics instead of reporting them.
pub(super) struct CollectedCheck {
    pub manifest_diagnostics: Vec<CollectedManifestDiagnostic>,
    pub diagnostics: Vec<moonbuild::execution::JsonBuildDiagnostic>,
    pub editable_sources: EditableSources,
    pub execution_failed: bool,
}

/// Run a check with JSON diagnostics and return them with the sources each
/// backend compiled. User logs go to `output` as in an ordinary check;
/// diagnostics are not rendered, and no diagnostic limit applies.
pub(super) fn run_check_collecting(
    cli: &UniversalFlags,
    cmd: &CheckSubcommand,
    output: &CommandOutput,
) -> anyhow::Result<CollectedCheck> {
    anyhow::ensure!(
        !cmd.watch && !cmd.fmt && !cmd.json,
        "a collecting check cannot watch, format, or render JSON"
    );
    let mut cmd = cmd.clone();
    cmd.build_flags.output_json = true;
    cmd.build_flags.no_render = false;
    cmd.build_flags.diagnostic_limit = None;
    let mut accumulator = CheckJsonAccumulator {
        source_selection: Some(Vec::new()),
        ..Default::default()
    };
    // Ordinary compiler errors may propose fixes; execution failures may not.
    let exit_code = collect_check_diagnostics(
        cli,
        &cmd,
        output,
        &mut accumulator,
        ManifestErrorPolicy::ContinueForFixes,
    )?;
    Ok(CollectedCheck {
        manifest_diagnostics: accumulator.manifest_diagnostics,
        diagnostics: accumulator.diagnostics,
        editable_sources: accumulator.editable_sources,
        execution_failed: accumulator.execution_failed
            || (exit_code != 0 && !accumulator.build_failed),
    })
}

fn collect_check_diagnostics(
    cli: &UniversalFlags,
    cmd: &CheckSubcommand,
    output: &CommandOutput,
    accumulator: &mut CheckJsonAccumulator,
    policy: ManifestErrorPolicy,
) -> anyhow::Result<i32> {
    let sources = accumulator
        .source_selection
        .as_ref()
        .map(|_| moonutil::diagnostic::ManifestSources::default());
    let records = std::sync::Mutex::new(Vec::new());
    let collect = |warning: ManifestWarning, level| {
        let denied = level == log::Level::Error;
        let diagnostic = moonbuild::execution::JsonBuildDiagnostic::manifest_warning(
            &warning,
            if denied { "error" } else { "warning" },
        );
        let original = sources
            .as_ref()
            .filter(|_| warning.fix.is_some())
            .and_then(|sources| {
                Some((
                    dunce::simplified(&warning.path).to_owned(),
                    sources.get(&warning.path)?,
                ))
            });
        records.lock().unwrap().push(CollectedManifestDiagnostic {
            diagnostic,
            original,
        });
        Ok(())
    };
    let result = run_check_impl(
        cli,
        cmd,
        output,
        Some(accumulator),
        &ManifestDiagnostics::new(&cmd.build_flags, sources.as_ref(), &collect, policy),
    );
    accumulator.manifest_diagnostics = records.into_inner().unwrap();
    accumulator.manifest_diagnostics.sort_by(|a, b| {
        a.diagnostic.value["path"]
            .as_str()
            .cmp(&b.diagnostic.value["path"].as_str())
    });
    result
}

fn run_check_json(
    cli: &UniversalFlags,
    cmd: &CheckSubcommand,
    output: &CommandOutput,
) -> CheckJsonOutcome {
    let incompatible = [
        (cmd.watch, "--watch"),
        (cli.dry_run, "--dry-run"),
        (cmd.fmt, "--fmt"),
        (cmd.build_flags.no_render, "--no-render"),
        (cmd.build_flags.output_json, "--output-json"),
    ]
    .into_iter()
    .filter_map(|(enabled, flag)| enabled.then_some(flag))
    .collect::<Vec<_>>();
    if !incompatible.is_empty() {
        return CheckJsonOutcome::from_error(
            2,
            format!("--json cannot be used with {}", incompatible.join(", ")),
        );
    }

    let mut json_cmd = cmd.clone();
    json_cmd.build_flags.output_json = true;
    let mut accumulator = CheckJsonAccumulator::default();
    let result = collect_check_diagnostics(
        cli,
        &json_cmd,
        output,
        &mut accumulator,
        ManifestErrorPolicy::StopBeforeBuild,
    );
    let mut field_errors = Vec::new();
    let exit_code = match result {
        Ok(code) => code,
        Err(error)
            if error
                .chain()
                .any(|cause| cause.is::<super::diagnostic::ReportedManifestError>()) =>
        {
            1
        }
        Err(error) => {
            if let Some(failures) = super::diagnostic::manifest_failures(&error) {
                field_errors = failures.diagnostics;
                for other in failures.other_errors {
                    accumulator.error(other);
                }
                1
            } else {
                accumulator.error(format!("{error:#}"));
                CHECK_JSON_ERROR_EXIT_CODE
            }
        }
    };
    // The executor has already selected compiler diagnostics under its limit.
    let warnings = std::mem::take(&mut accumulator.manifest_diagnostics)
        .into_iter()
        .map(|record| record.diagnostic);
    for diagnostic in field_errors
        .iter()
        .map(moonbuild::execution::JsonBuildDiagnostic::from)
        .chain(warnings)
    {
        let is_error = diagnostic.value["level"] == "error";
        if is_error {
            accumulator.diagnostic_errors += 1;
        } else {
            accumulator.diagnostic_warnings += 1;
        }
        if cmd
            .build_flags
            .diagnostic_limit
            .is_none_or(|limit| accumulator.diagnostics.len() < limit)
        {
            accumulator.diagnostics.push(diagnostic);
        } else if is_error {
            accumulator.hidden_diagnostic_errors += 1;
        } else {
            accumulator.hidden_diagnostic_warnings += 1;
        }
    }
    CheckJsonOutcome {
        exit_code,
        accumulator,
    }
}

#[instrument(skip_all)]
pub(super) fn run_check(
    cli: &UniversalFlags,
    cmd: &CheckSubcommand,
    output: &CommandOutput,
) -> anyhow::Result<i32> {
    let destination = CommandDiagnostics::Build(output, &cmd.build_flags);
    let emit = |warning, level| destination.emit(&warning, level);
    run_check_impl(
        cli,
        cmd,
        output,
        None,
        &ManifestDiagnostics::new(
            &cmd.build_flags,
            destination.sources(),
            &emit,
            ManifestErrorPolicy::StopBeforeBuild,
        ),
    )
}

fn run_check_impl(
    cli: &UniversalFlags,
    cmd: &CheckSubcommand,
    output: &CommandOutput,
    mut json: Option<&mut CheckJsonAccumulator>,
    reporter: &ManifestDiagnostics<'_>,
) -> anyhow::Result<i32> {
    let user_log = output.user_log();
    if cmd.fmt {
        let mut cli_for_fmt = cli.clone();
        cli_for_fmt.quiet = true;
        let fmt_output = CommandOutput::new(LevelFilter::Error);
        // Check diagnoses the manifests during its own discovery with the requested
        // warning policy and output mode. Formatting reads them only to plan its work.
        let fmt_exit_code = crate::cli::fmt::run_fmt_with_reporter(
            &cli_for_fmt,
            crate::cli::FmtSubcommand {
                check: false,
                sort_input: false,
                warn: true,
                path: cmd.path.clone(),
                args: vec![],
            },
            &fmt_output,
            &moonutil::diagnostic::WithManifestSources {
                sources: reporter.sources(),
                reporter: &moonutil::diagnostic::IgnoreDiagnostics,
            },
        )?;
        if fmt_exit_code != 0 {
            user_log.warn("formatting code failed");
        }
    }

    let (mut dirs, single_file) = if let Some(path) =
        super::standalone_mbtx_path(&cmd.path, "moon check")?
    {
        let single_file = cli.source_tgt_dir.single_file_package_dirs(path)?;
        (single_file.package_dirs, Some(single_file.input_path))
    } else {
        // Check if we're running within a project.
        let query = cli.source_tgt_dir.query(cli.workspace_env.clone())?;
        match query.probe_project()? {
            ProjectProbe::Found(_) => {
                let dirs = query.select(user_log)?.package_dirs()?;
                (dirs, None)
            }
            ProjectProbe::NotFound(not_found) => match cmd.path.as_slice() {
                [path] => {
                    let single_file = cli.source_tgt_dir.single_file_package_dirs(path)?;
                    (single_file.package_dirs, Some(single_file.input_path))
                }
                [] => return Err(not_found.into_error().into()),
                _ => {
                    anyhow::bail!("standalone single-file `moon check` expects exactly one `PATH`");
                }
            },
        }
    };
    if let Some(selection) = json
        .as_deref_mut()
        .and_then(|json| json.source_selection.as_mut())
    {
        // Standalone discovery preserves the invoked filename (and its source
        // format), even for a symlink. Use that same resolved input identity.
        *selection = if let Some(path) = &single_file {
            vec![path.clone()]
        } else {
            cmd.path
                .iter()
                .map(|path| {
                    dunce::canonicalize(path).with_context(|| {
                        format!("failed to resolve source selector `{}`", path.display())
                    })
                })
                .collect::<anyhow::Result<_>>()?
        };
    }
    let watch_ignored_subtree = dirs.target_dir.clone();
    if cmd.watch {
        dirs.target_dir = dirs.target_dir.join(WATCH_MODE_DIR);
    }

    let targets = if cmd.build_flags.target.is_empty() {
        Vec::new()
    } else {
        lower_surface_targets(&cmd.build_flags.target)
    };

    // Standalone inputs require their own resolution front end, but their
    // target plans converge with project checks in `run_planned_checks`.
    // Standalone Check is currently one-shot; only project checks enter the
    // watcher below.
    if let Some(single_file_path) = single_file.as_deref() {
        let result = run_check_for_single_file_rr(
            cli,
            cmd,
            single_file_path,
            &dirs,
            &targets,
            output,
            json,
            reporter,
        );
        return match targets.as_slice() {
            [] => result,
            [target] => result.context(format!("failed to run check for target {target:?}")),
            _ => result.context(format!("failed to run check for targets {targets:?}")),
        };
    }

    if targets.is_empty() {
        return run_check_normal_internal(
            cli,
            cmd,
            &dirs,
            &watch_ignored_subtree,
            None,
            output,
            json,
            reporter,
        );
    }

    if cmd.watch {
        let mut ret_value = 0;
        for t in targets {
            let x = run_check_normal_internal(
                cli,
                cmd,
                &dirs,
                &watch_ignored_subtree,
                Some(t),
                output,
                json.as_deref_mut(),
                reporter,
            )
            .context(format!("failed to run check for target {t:?}"))?;
            ret_value = ret_value.max(x);
        }
        return Ok(ret_value);
    }

    let discovered = sync_and_discover_check_project(cmd, &dirs, output.user_log(), reporter)
        .context("Failed to calculate build plan")?;
    let session = BuildSession::new(&dirs.target_dir, cli.dry_run, output.user_log())
        .with_context(|| {
            format!(
                "failed to acquire build lock in target directory `{}`",
                dirs.target_dir.display()
            )
        })?;
    let result = run_check_normal_rr_from_discovered(
        &session, cli, cmd, &dirs, false, &targets, discovered, output, json, reporter,
    )
    .with_context(|| match targets.as_slice() {
        [target] => format!("failed to run check for target {target:?}"),
        _ => format!("failed to run check for targets {targets:?}"),
    })?;
    Ok(if result.ok { 0 } else { 1 })
}

/// Resolves a standalone input once and plans every selected Target Backend.
/// Finalization and execution are shared with project checks.
#[allow(clippy::too_many_arguments)]
fn run_check_for_single_file_rr(
    cli: &UniversalFlags,
    cmd: &CheckSubcommand,
    single_file_path: &Path,
    dirs: &PackageDirs,
    selected_target_backends: &[TargetBackend],
    output: &CommandOutput,
    json: Option<&mut CheckJsonAccumulator>,
    reporter: &ManifestDiagnostics<'_>,
) -> anyhow::Result<i32> {
    let user_log = output.user_log();
    let PackageDirs { target_dir, .. } = dirs;
    if cmd.patch_file.is_some() {
        anyhow::bail!("standalone single-file `moon check` does not support `--patch-file`");
    }

    std::fs::create_dir_all(target_dir).context("failed to create target directory")?;

    // Manually synthesize and resolve single file project
    let preparation_config = moonbuild::prepare::ProjectPreparationConfig::new(
        cmd.auto_sync_flags.frozen,
        cmd.build_flags.enable_coverage,
    )
    .with_jobs(cmd.build_flags.jobs);
    let discovery = moonbuild::prepare::discover_single_file_project(
        &preparation_config,
        dirs,
        single_file_path,
        false,
        user_log,
        reporter,
    );
    let (discovered, backend) = reporter.finish(discovery.map_err(Into::into))?;
    let target_backends = super::selection::single_file_target_backends(
        &discovered,
        selected_target_backends,
        backend,
        user_log,
    );
    let configurations = target_backends
        .iter()
        .map(|&backend| cmd.build_flags.configuration(backend, RunMode::Check))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let resolution = discovered.resolve_packages(&target_backends, user_log, reporter);
    let resolved = reporter.finish(resolution.map_err(Into::into))?;

    let session = BuildSession::new(target_dir, cli.dry_run, user_log).with_context(|| {
        format!(
            "failed to acquire build lock in target directory `{}`",
            target_dir.display()
        )
    })?;

    let mut planned_runs = Vec::with_capacity(target_backends.len());
    for configuration in configurations {
        let compile_config = cmd.build_flags.compile_config(
            cli,
            configuration,
            target_dir,
            RunMode::Check,
            user_log,
            &resolved,
        )?;
        let intent =
            get_user_intents_single_file(&resolved, compile_config.configuration().backend)?;
        planned_runs.push(
            session
                .plan(
                    compile_config,
                    intent,
                    resolved.clone(),
                    cmd.build_flags.jobs,
                    cmd.auto_sync_flags.frozen,
                )
                .context("Failed to calculate build plan")?,
        );
    }

    run_planned_checks(&session, cli, cmd, dirs, planned_runs, true, output, json)
        .map(|ok| if ok { 0 } else { 1 })
}

fn get_user_intents_single_file(
    discovered: &moonbuild_rupes_recta::DiscoveredProject,
    _backend: TargetBackend,
) -> Result<BuildRequest, anyhow::Error> {
    let m_packages = discovered
        .pkg_dirs
        .packages_for_module(discovered.local_modules()[0])
        .context("single-file project must resolve a local module")?;
    let pkg = *m_packages
        .iter()
        .next()
        .context("single-file project must resolve exactly one package")?
        .1;

    Ok(vec![UserIntent::Check(pkg)].into())
}

#[instrument(skip_all)]
#[allow(clippy::too_many_arguments)]
fn run_check_normal_internal(
    cli: &UniversalFlags,
    cmd: &CheckSubcommand,
    dirs: &PackageDirs,
    watch_ignored_subtree: &Path,
    selected_target_backend: Option<TargetBackend>,
    output: &CommandOutput,
    json: Option<&mut CheckJsonAccumulator>,
    reporter: &ManifestDiagnostics<'_>,
) -> anyhow::Result<i32> {
    if let Some(json) = json {
        return run_check_normal_internal_rr(
            cli,
            cmd,
            dirs,
            false,
            selected_target_backend,
            output,
            Some(json),
            reporter,
        )
        .map(|output| if output.ok { 0 } else { 1 });
    }
    let run_once = || -> anyhow::Result<WatchOutput> {
        run_check_normal_internal_rr(
            cli,
            cmd,
            dirs,
            cmd.watch,
            selected_target_backend,
            output,
            None,
            reporter,
        )
    };
    if cmd.watch {
        watching(
            || {
                output.manifest_sources.clear();
                super::runtime::report_manifest_failure(
                    run_once(),
                    cmd.build_flags.output_style(),
                    output,
                    WatchOutput::default(),
                )
            },
            &dirs.source_dir,
            watch_ignored_subtree,
        )
    } else {
        run_once().map(|output| if output.ok { 0 } else { 1 })
    }
}

#[instrument(skip_all)]
#[allow(clippy::too_many_arguments)]
fn run_check_normal_internal_rr(
    cli: &UniversalFlags,
    cmd: &CheckSubcommand,
    dirs: &PackageDirs,
    watch: bool,
    selected_target_backend: Option<TargetBackend>,
    output: &CommandOutput,
    json: Option<&mut CheckJsonAccumulator>,
    reporter: &ManifestDiagnostics<'_>,
) -> anyhow::Result<WatchOutput> {
    let user_log = output.user_log();
    let discovered = sync_and_discover_check_project(cmd, dirs, user_log, reporter)
        .context("Failed to calculate build plan")?;
    let session =
        BuildSession::new(&dirs.target_dir, cli.dry_run, user_log).with_context(|| {
            format!(
                "failed to acquire build lock in target directory `{}`",
                dirs.target_dir.display()
            )
        })?;
    run_check_normal_rr_from_discovered(
        &session,
        cli,
        cmd,
        dirs,
        watch,
        selected_target_backend.as_slice(),
        discovered,
        output,
        json,
        reporter,
    )
}

/// Plans and executes a check from a discovered project.
///
/// The supplied session protects planning and execution with the target-directory lock.
#[allow(clippy::too_many_arguments)]
fn run_check_normal_rr_from_discovered(
    session: &BuildSession,
    cli: &UniversalFlags,
    cmd: &CheckSubcommand,
    dirs: &PackageDirs,
    watch: bool,
    selected_target_backends: &[TargetBackend],
    discovered: moonbuild_rupes_recta::DiscoveredProject,
    output: &CommandOutput,
    json: Option<&mut CheckJsonAccumulator>,
    reporter: &ManifestDiagnostics<'_>,
) -> anyhow::Result<WatchOutput> {
    let source_dir = &dirs.source_dir;
    let prebuild_list = if watch {
        rr_get_prebuild_watch_paths(&discovered)
    } else {
        PrebuildWatchPaths {
            ignored_paths: Vec::new(),
            watched_paths: Vec::new(),
        }
    };
    let planned_runs = plan_check_rr_from_discovered(
        session,
        cli,
        cmd,
        source_dir,
        selected_target_backends,
        discovered,
        reporter,
    )
    .context("Failed to calculate build plan")?;

    // Publishing interfaces writes into the watched source tree; those writes
    // must not trigger another check.
    let mut ignored_paths = prebuild_list.ignored_paths;
    if watch {
        ignored_paths.extend(planned_runs.iter().flat_map(|(meta, _)| {
            crate::cli::generated_mbti::generated_mbti_artifacts(meta).map(|(package, _)| {
                crate::cli::generated_mbti::generated_mbti_dest(&meta.resolved_project, package)
            })
        }));
    }

    let ok = run_planned_checks(
        session,
        cli,
        cmd,
        dirs,
        planned_runs,
        cmd.package_path.is_none() && cmd.path.is_empty(),
        output,
        json,
    )?;

    Ok(WatchOutput {
        ok,
        additional_ignored_paths: ignored_paths,
        additional_watched_paths: prebuild_list.watched_paths,
    })
}

/// Finalizes metadata and executes checks planned by either resolution front
/// end.
///
/// The supplied session protects planning and execution with the target-directory lock.
#[allow(clippy::too_many_arguments)]
fn run_planned_checks(
    session: &BuildSession,
    cli: &UniversalFlags,
    cmd: &CheckSubcommand,
    dirs: &PackageDirs,
    planned_runs: Vec<(BuildMeta, BuildInput)>,
    publish_metadata: bool,
    output: &CommandOutput,
    json: Option<&mut CheckJsonAccumulator>,
) -> anyhow::Result<bool> {
    if planned_runs.is_empty() {
        return Ok(true);
    }

    let PackageDirs { source_dir, .. } = dirs;
    if cli.dry_run {
        output.write_result(|writer| {
            let build_inputs = planned_runs.into_iter().map(|(_, input)| input).collect();
            let build_input = BuildInput::compose(build_inputs).map_err(std::io::Error::other)?;
            crate::dry_run::write_dry_run(writer, &build_input, source_dir)?;
            Ok::<_, std::io::Error>(())
        })?;
        return Ok(true);
    }

    let mut cfg = cmd
        .build_flags
        .execution_config(&cli.unstable_feature, cli.verbose);
    cfg.patch_file = cmd.patch_file.clone();
    cfg.explain_errors |= cmd.explain;
    let metadata = if publish_metadata {
        MetadataOutput::Check(source_dir)
    } else {
        MetadataOutput::Compiler
    };

    let (build_metas, build_inputs): (Vec<_>, Vec<_>) = planned_runs.into_iter().unzip();
    let build_input = BuildInput::compose(build_inputs)?;
    let successful = if let Some(json) = json {
        json.record_editable_sources(&build_metas, &build_input);
        let result = session.execute_json(
            &cfg.with_suppressed_progress(true),
            build_input,
            &build_metas.iter().collect::<Vec<_>>(),
            metadata,
        )?;
        let successful = result.successful();
        json.append_build(result, output.user_log());
        successful
    } else {
        let result = session.execute(
            &cfg,
            build_input,
            &build_metas.iter().collect::<Vec<_>>(),
            metadata,
        )?;
        result.print_summary(cli.quiet);
        if !result.successful() {
            output.user_log().error("failed when checking project");
        }
        result.successful()
    };
    // A failed build may leave interfaces of earlier runs in the target
    // directory, so only a successful check publishes them.
    if successful {
        publish_generated_mbti(&build_metas, output.user_log());
    }
    Ok(successful)
}

/// Copy generated interfaces over their `pkg.generated.mbti`.
///
/// Timestamps cannot tell whether a published file is current: one restored
/// from another revision is newer than the generated interface, and moving
/// declarations regenerates an identical interface. Only differing content is
/// written, so an up-to-date file is never touched.
fn publish_generated_mbti(build_metas: &[BuildMeta], user_log: &UserLog) {
    for meta in build_metas {
        for (package, generated) in crate::cli::generated_mbti::generated_mbti_artifacts(meta) {
            let dest =
                crate::cli::generated_mbti::generated_mbti_dest(&meta.resolved_project, package);
            if let Err(e) = write_if_changed(generated, &dest) {
                user_log.warn(format!("failed to update `{}`: {e}", dest.display()));
            }
        }
    }
}

fn write_if_changed(src: &Path, dest: &Path) -> std::io::Result<()> {
    let content = std::fs::read(src)?;
    match std::fs::read(dest) {
        Ok(published) if published == content => return Ok(()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    std::fs::write(dest, content)
}

fn sync_and_discover_check_project(
    cmd: &CheckSubcommand,
    dirs: &PackageDirs,
    user_log: &UserLog,
    reporter: &ManifestDiagnostics<'_>,
) -> anyhow::Result<moonbuild_rupes_recta::DiscoveredProject> {
    let preparation_config = moonbuild::prepare::ProjectPreparationConfig::new(
        cmd.auto_sync_flags.frozen,
        cmd.build_flags.enable_coverage,
    )
    .with_jobs(cmd.build_flags.jobs);
    let discovery = moonbuild::prepare::sync_and_discover_project(
        &preparation_config,
        dirs,
        user_log,
        reporter,
    );
    reporter.finish(discovery)
}

/// Selects backend plans, resolves packages, then plans each selected backend.
pub(super) fn plan_check_rr_from_discovered(
    session: &BuildSession,
    cli: &UniversalFlags,
    cmd: &CheckSubcommand,
    source_dir: &Path,
    selected_target_backends: &[TargetBackend],
    discovered: moonbuild_rupes_recta::DiscoveredProject,
    reporter: &ManifestDiagnostics<'_>,
) -> anyhow::Result<Vec<(BuildMeta, BuildInput)>> {
    let user_log = session.user_log();
    let selections = select_check_plans(
        &discovered,
        cmd,
        source_dir,
        selected_target_backends,
        user_log,
    )?;
    let configurations = selections
        .iter()
        .map(|selection| {
            cmd.build_flags
                .configuration(selection.target_backend, RunMode::Check)
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let target_backends = configurations
        .iter()
        .map(|configuration| configuration.backend)
        .collect::<Vec<_>>();
    let resolution = discovered.resolve_packages(&target_backends, user_log, reporter);
    let resolved_project = reporter.finish(resolution.map_err(Into::into))?;
    selections
        .into_iter()
        .zip(configurations)
        .map(|(selection, configuration)| {
            plan_check_rr_for_selection(
                session,
                cli,
                cmd,
                session.target_dir(),
                (configuration, selection.packages),
                resolved_project.clone(),
                user_log,
            )
        })
        .collect()
}

fn select_check_plans(
    discovered: &moonbuild_rupes_recta::DiscoveredProject,
    cmd: &CheckSubcommand,
    source_dir: &Path,
    selected_target_backends: &[TargetBackend],
    user_log: &UserLog,
) -> anyhow::Result<Vec<TargetPackageGroup>> {
    if selected_target_backends.is_empty() {
        validate_selector_flags_before_split(discovered, cmd, source_dir, None, user_log)?;
        let selections =
            resolve_check_target_selections(discovered, cmd, source_dir, None, user_log)?;
        if selections.is_empty() {
            // Keep one empty plan so a project without packages still
            // publishes its package metadata.
            return Ok(vec![TargetPackageGroup {
                target_backend: super::selection::local_modules_preferred_target(
                    discovered, user_log,
                )
                .unwrap_or_default(),
                packages: Vec::new(),
            }]);
        }
        return Ok(selections);
    }

    let mut plans = Vec::new();
    for &target_backend in selected_target_backends {
        validate_selector_flags_before_split(
            discovered,
            cmd,
            source_dir,
            Some(target_backend),
            user_log,
        )?;
        let selections = resolve_check_target_selections(
            discovered,
            cmd,
            source_dir,
            Some(target_backend),
            user_log,
        )?;
        plans.extend(selections);
    }
    Ok(plans)
}

/// Plans one backend for the packages selected before resolution.
fn plan_check_rr_for_selection(
    session: &BuildSession,
    cli: &UniversalFlags,
    cmd: &CheckSubcommand,
    target_dir: &Path,
    selection: (BuildConfiguration, Vec<PackageId>),
    resolved_project: moonbuild_rupes_recta::ResolvedProject,
    user_log: &UserLog,
) -> anyhow::Result<(BuildMeta, BuildInput)> {
    let (configuration, packages) = selection;
    let compile_config = cmd.build_flags.compile_config(
        cli,
        configuration,
        target_dir,
        RunMode::Check,
        user_log,
        &resolved_project,
    )?;
    let mut intent = calc_user_intent(packages, cmd.patch_file.as_deref())?;
    add_generated_mbti_intents(
        &mut intent,
        &resolved_project,
        compile_config.configuration().backend,
        cmd,
    );
    session.plan(
        compile_config,
        intent,
        resolved_project,
        cmd.build_flags.jobs,
        cmd.auto_sync_flags.frozen,
    )
}

fn validate_selector_flags_before_split(
    discovered: &moonbuild_rupes_recta::DiscoveredProject,
    cmd: &CheckSubcommand,
    source_dir: &Path,
    target_backend: Option<TargetBackend>,
    user_log: &UserLog,
) -> anyhow::Result<()> {
    if cmd.patch_file.is_none() {
        return Ok(());
    }

    let selected =
        resolve_selected_packages(discovered, cmd, source_dir, target_backend, user_log)?;
    if cmd.patch_file.is_some() && selected.len() != 1 {
        anyhow::bail!("`--patch-file` requires the selector to resolve to a single package");
    }
    Ok(())
}

fn resolve_check_target_selections(
    discovered: &moonbuild_rupes_recta::DiscoveredProject,
    cmd: &CheckSubcommand,
    source_dir: &Path,
    selected_target_backend: Option<TargetBackend>,
    user_log: &UserLog,
) -> anyhow::Result<Vec<TargetPackageGroup>> {
    if let Some(target_backend) = selected_target_backend {
        let packages =
            resolve_selected_packages(discovered, cmd, source_dir, Some(target_backend), user_log)?;
        return Ok(vec![TargetPackageGroup {
            target_backend,
            packages,
        }]);
    }

    let selected = resolve_selected_packages(discovered, cmd, source_dir, None, user_log)?;
    let selections = group_packages_by_preferred_backend(discovered, selected);

    let mut filtered = Vec::new();
    for selection in selections {
        let packages = filter_packages_for_backend(
            discovered,
            selection.packages,
            selection.target_backend,
            user_log,
        )?;
        if !packages.is_empty() {
            filtered.push(TargetPackageGroup {
                target_backend: selection.target_backend,
                packages,
            });
        }
    }

    Ok(filtered)
}

fn resolve_selected_packages(
    discovered: &moonbuild_rupes_recta::DiscoveredProject,
    cmd: &CheckSubcommand,
    source_dir: &Path,
    target_backend: Option<TargetBackend>,
    user_log: &UserLog,
) -> anyhow::Result<Vec<PackageId>> {
    if let Some(filter_path) = cmd.package_path.as_deref() {
        let (dir, _) = canonicalize_with_filename(&source_dir.join(filter_path))?;
        let pkg = filter_pkg_by_dir(discovered, &dir)?;
        if let Some(target_backend) = target_backend {
            ensure_package_supports_backend(discovered, pkg, target_backend)?;
        }
        return Ok(vec![pkg]);
    }

    if !cmd.path.is_empty() {
        if let Some(target_backend) = target_backend {
            return select_supported_packages(discovered, &cmd.path, target_backend, user_log);
        }
        return Ok(select_packages(discovered, &cmd.path, user_log)?
            .into_iter()
            .map(|(_, pkg_id)| pkg_id)
            .collect());
    }

    Ok(super::selection::local_packages(discovered)
        .filter(|&pkg| {
            target_backend.is_none_or(|backend| package_supports_backend(discovered, pkg, backend))
        })
        .collect())
}

fn filter_packages_for_backend(
    discovered: &moonbuild_rupes_recta::DiscoveredProject,
    packages: Vec<PackageId>,
    target_backend: TargetBackend,
    user_log: &UserLog,
) -> anyhow::Result<Vec<PackageId>> {
    let mut supported = Vec::new();
    let mut unsupported = Vec::new();

    for pkg in packages {
        if package_supports_backend(discovered, pkg, target_backend) {
            supported.push(pkg);
        } else {
            unsupported.push(pkg);
        }
    }

    if supported.is_empty() && !unsupported.is_empty() {
        if let [pkg] = unsupported.as_slice() {
            ensure_package_supports_backend(discovered, *pkg, target_backend)?;
        } else {
            ensure_packages_support_backend(
                discovered,
                unsupported.iter().copied(),
                target_backend,
            )?;
        }
    }

    for pkg in unsupported {
        let pkg_id = pkg;
        let pkg = discovered.pkg_dirs.get_package(pkg_id);
        user_log.info(format!(
            "skipping package `{}` because it does not support the selected target backend `{}`. Supported backends: {}",
            pkg.fqn,
            target_backend,
            format_supported_backends(discovered, pkg_id),
        ));
    }

    Ok(supported)
}

/// Check the packages selected for one backend plan.
fn calc_user_intent(
    packages: Vec<PackageId>,
    patch_file: Option<&Path>,
) -> anyhow::Result<BuildRequest> {
    let directive = build_directive_for_selected_packages(&packages, patch_file)?;
    Ok((
        packages.into_iter().map(UserIntent::Check).collect(),
        directive,
    )
        .into())
}

/// Request interface generation for the checked local packages whose
/// `pkg.generated.mbti` belongs to `target_backend`.
///
/// Like `moon info`, only a package's preferred backend owns its published
/// interface, so checking another backend never rewrites it. A check with
/// `--patch-file` does not reflect the package sources and publishes nothing.
fn add_generated_mbti_intents(
    intent: &mut BuildRequest,
    resolved: &moonbuild_rupes_recta::ResolvedProject,
    target_backend: TargetBackend,
    cmd: &CheckSubcommand,
) {
    if cmd.no_mbti || cmd.patch_file.is_some() {
        return;
    }
    let local_modules = resolved.local_modules();
    let info_intents: Vec<_> = intent
        .intents
        .iter()
        .filter_map(|intent| match intent {
            UserIntent::Check(pkg) => Some(*pkg),
            _ => None,
        })
        .filter(|&pkg| local_modules.contains(&resolved.pkg_dirs.get_package(pkg).module))
        .filter(|&pkg| preferred_target_backend_for_package(resolved, pkg) == target_backend)
        .map(UserIntent::Info)
        .collect();
    intent.intents.extend(info_intents);
}

fn build_directive_for_selected_packages(
    selected: &[moonbuild_rupes_recta::model::PackageId],
    patch_file: Option<&Path>,
) -> anyhow::Result<moonbuild_rupes_recta::build_plan::InputDirective> {
    if let [pkg] = selected {
        return super::build_flags::build_patch_directive_for_package(
            *pkg,
            None,
            patch_file,
            moonbuild_rupes_recta::model::TargetKind::Source,
        );
    }

    if patch_file.is_some() {
        anyhow::bail!("`--patch-file` requires the selector to resolve to a single package");
    }
    Ok(Default::default())
}
