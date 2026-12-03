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

/*!
    Run tests and interpret the results.

    # Workflow overview

    ## A normal test workflow

    1. Build test executable (using [`moonbuild::compile::BuildSession`])
    2. Run tests using [`run_tests`]
    3. Interpret and print the test results using [`ReplaceableTestResults::print_result`]

    ## Tests with snapshot promotion

    Currently, snapshot promotion of tests require rerunning the test suite
    after the values are promoted. The workflow is as follows:

    1. Build test executable as usual
    2. Run first test pass as usual
    3. After the initial test results are generated, pass it to the following:
    4. Loop with the result of the last test run, with capped iteration count:
        1. Scan the test result for any files to promote. If none, break.
        2. Perform the promotion for the given files, and keep track of which
           tests (package, file, index) are promoted.
        3. Rerun the build of the affected packages.
        4. Rerun the affected tests using the filter generated from the tracking.
        5. Merge the new result with the main one, while keeping a copy locally
           for the next iteration.
    5. After the loop, print the final result as usual.

    ## Future improvements

    There is an ongoing discussion about the snapshot promotion behavior. If we
    can change the snapshot promotion approach to single-pass, we will be able
    to greatly simplify the snapshot promotion routine. In particular, we can
    remove the iterative running behavior, have real time test result printing,
    and remove the [`ReplaceableTestResults`] type altogether. (known issue: the
    line numbers will still be stale, but we can mitigate it locally)

    Check the discussion at [core#2684](https://github.com/moonbitlang/core/issues/2684).
*/

mod expect;
mod filter;
mod promotion;
mod report;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::test_metadata::{MbtTestInfo, MooncGenTestInfo};
use anyhow::Context;
use indexmap::IndexMap;
use moonbuild::BuildMeta;
use moonbuild_rupes_recta::{
    build_plan::ArtifactKey, discover::DiscoverResult, model::BuildTarget,
};
use moonutil::constants::{
    MOON_COVERAGE_DELIMITER_BEGIN, MOON_COVERAGE_DELIMITER_END, MOON_TEST_DELIMITER_BEGIN,
    MOON_TEST_DELIMITER_END,
};
use serde::{Deserialize, Serialize};
use tracing::{debug, info, instrument, trace, warn};

use super::{run_with_parallelism, runtime::TestArgs, section_capture::SectionCapture};
use expect::{ERROR, EXPECT_FAILED, RUNTIME_ERROR, SNAPSHOT_TESTING};
use filter::apply_filter;
pub(crate) use filter::{PackageFilter, PanicTestSupport, TestFilter, TestIndex, TestIndexRange};
pub(crate) use promotion::perform_promotion;
use report::{BATCHBENCH, print_test_result};

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum TestDriverEvent {
    Start {
        file: String,
        index: u32,
        #[serde(default)]
        typed_results: bool,
    },
    Unsupported {
        file: String,
        index: u32,
    },
    Result {
        file: String,
        index: u32,
        message: String,
        #[serde(default)]
        outcome: DriverResultOutcome,
    },
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum DriverResultOutcome {
    // Results from older drivers and Moonrun releases carry only a diagnostic.
    #[default]
    Unspecified,
    Return,
    Error,
    Panic,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
struct TestStatistics {
    package: String,
    filename: String,
    index: String,
    test_name: String,
    message: String,
}

impl TestStatistics {
    fn new(package: &str, file: &str, info: &MbtTestInfo, message: String) -> Self {
        Self {
            package: package.to_owned(),
            filename: file.to_owned(),
            index: info.index.to_string(),
            test_name: info.name.clone().unwrap_or_default(),
            message,
        }
    }
}

impl std::fmt::Display for TestStatistics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}::{}::test#{}, message: {}",
            self.package, self.filename, self.test_name, self.message
        )
    }
}

#[derive(Debug, Clone)]
pub(crate) struct TestOutlineEntry {
    pub package: String,
    pub file: String,
    pub index: u32,
    pub name: Option<String>,
    pub line_number: Option<usize>,
}

#[derive(Debug, Clone, Copy)]
enum TestResultKind {
    Passed,
    Unsupported,
    ExpectTestFailed,
    SnapshotTestFailed,
    RuntimeError,
    ExpectPanic,
    Failed,
}

#[derive(Debug, Clone)]
struct TestCaseResult {
    kind: TestResultKind,
    raw: Arc<TestStatistics>,
    // The metadata structure is read per-executable, so we better own it.
    // Known issue: line numbers can be stale if we are promoting tests
    meta: MbtTestInfo,
}

fn resolve_test_parallelism(no_parallelize: bool, jobs: Option<usize>, bench: bool) -> usize {
    // Keep benchmarks sequential unless requested, since contention affects timings.
    if no_parallelize || (bench && jobs.is_none()) {
        1
    } else {
        moonbuild::execution::resolve_parallelism(jobs).max(1)
    }
}

/// Run the tests compiled in this session. Does **not** print or update
/// snapshots.
///
/// An external driver should check the results for reruns. See [module-level
/// docs](crate::run::runtest) for more information about the workflow.
#[instrument(level = "debug", skip(build_meta, filter, moonrun_policy))]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_tests(
    build_meta: Arc<BuildMeta>,
    source_dir: &Path,
    target_dir: &Path,
    filter: &TestFilter,
    include_skipped: bool,
    bench: bool,
    no_parallelize: bool,
    parallelism: Option<usize>,
    moonrun_policy: Option<&Path>,
    user_log: &moonutil::user_log::UserLog,
) -> anyhow::Result<(ReplaceableTestResults, usize)> {
    let TestInvocations {
        runnable: invocations,
        skipped,
        unsupported: mut stats,
    } = collect_test_invocations(
        &build_meta,
        filter,
        include_skipped,
        bench,
        PanicTestSupport::for_test_run(build_meta.target_backend(), bench),
    )?;
    debug!(count = invocations.len(), "collected test invocations");

    // Benchmarks are timed, so they must not share a process; see
    // [`isolate_invocations`].
    let invocations = if bench {
        let invocations = isolate_invocations(invocations);
        debug!(
            count = invocations.len(),
            "isolated each benchmark into its own run"
        );
        invocations
    } else if matches!(
        super::ExecutionMode::from(build_meta.target_backend()),
        super::ExecutionMode::Native
    ) {
        invocations
            .into_iter()
            .flat_map(TestInvocation::isolate_native_panics)
            .collect()
    } else {
        invocations
    };

    let parallelism = resolve_test_parallelism(no_parallelize, parallelism, bench);

    if parallelism > 1 && invocations.len() > 1 {
        debug!(
            parallelism = parallelism.min(invocations.len()),
            invocations = invocations.len(),
            "running test invocations in parallel"
        );
    }

    let ctx = Arc::new(TestRunCtx {
        build_meta,
        source_dir: source_dir.to_owned(),
        target_dir: target_dir.to_owned(),
        moonrun_policy: moonrun_policy.map(Path::to_owned),
        user_log: user_log.clone(),
    });
    let results = run_with_parallelism(
        invocations.into_iter().map(|invocation| {
            let ctx = Arc::clone(&ctx);
            async move {
                debug!(
                    target = ?invocation.target,
                    executable = %invocation.executable.display(),
                    "running test invocation"
                );
                run_one_test_executable(&ctx, &invocation)
                    .await
                    .map(|result| (invocation.target, result))
            }
        }),
        parallelism,
    )
    .await?;

    for (target, result) in results {
        let cases_for_target = result.map.values().map(IndexMap::len).sum::<usize>();
        trace!(?target, cases = cases_for_target, "merging test results");
        stats.merge_with_target(target, result);
    }
    let summary = stats.summary(skipped);
    info!(
        total = summary.total(),
        passed = summary.passed,
        failed = summary.failed,
        skipped,
        unsupported = summary.unsupported,
        "test run completed"
    );

    Ok((stats, skipped))
}

#[derive(Debug)]
struct TestExecutableToRun<'a> {
    target: BuildTarget,
    executable: &'a Path,
    meta: &'a Path,
}

#[derive(Debug, Clone)]
pub(crate) struct TestInvocation {
    pub(crate) target: BuildTarget,
    pub(crate) executable: PathBuf,
    pub(crate) args: TestArgs,
    meta: Arc<TestsByFile>,
    isolated_panic: Option<(String, u32)>,
}

/// Context for running a single compiled test executable. This is for reducing
/// the number of parameters shifted around.
struct TestRunCtx {
    /// Build outputs and target backend
    build_meta: Arc<BuildMeta>,
    /// Source directory; used for rendering commands in user logs.
    source_dir: PathBuf,
    /// Target directory; coverage output destination
    target_dir: PathBuf,
    /// Optional Moonrun Policy applied to Wasm test executables.
    moonrun_policy: Option<PathBuf>,
    /// User-facing verbose command output.
    user_log: moonutil::user_log::UserLog,
}

/// A container of test results corresponding to each test artifact, and
/// can be replaced by later test runs upon test result updates.
#[derive(Default, Debug)]
pub(crate) struct ReplaceableTestResults {
    map: IndexMap<BuildTarget, TargetTestResult>,
}

/// The test result for a single build target
#[derive(Default, Clone, Debug)]
struct TargetTestResult {
    /// `Map<file, Map<index, result>>`
    map: IndexMap<String, IndexMap<u32, TestCaseResult>>,
}

#[derive(Default, Debug)]
pub(crate) struct TestSummary {
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub unsupported: usize,
}

impl TestSummary {
    pub fn total(&self) -> usize {
        self.passed + self.failed + self.skipped + self.unsupported
    }
}

impl ReplaceableTestResults {
    #[instrument(level = "trace", skip(self, result))]
    fn merge_with_target(&mut self, target: BuildTarget, result: TargetTestResult) {
        let entry = self.map.entry(target).or_default();
        for (file, file_map) in result.map {
            let file_entry = entry.map.entry(file).or_default();
            for (index, case) in file_map {
                trace!(?target, index, "storing individual test case");
                file_entry.insert(index, case);
            }
        }
    }

    #[allow(unused)] // test promotion will use it
    pub(crate) fn merge(&mut self, other: &ReplaceableTestResults) {
        for (target, result) in &other.map {
            // inefficient but should not be bottleneck
            self.merge_with_target(*target, result.clone());
        }
    }

    #[instrument(level = "debug", skip(self, meta))]
    pub(crate) fn print_result(&self, meta: &BuildMeta, verbose: bool, json: bool) {
        debug!(
            target_count = self.map.len(),
            verbose, "printing collected test results"
        );
        for (target, result) in &self.map {
            let module_name = meta
                .resolved_project
                .pkg_dirs
                .get_package(target.package)
                .fqn
                .module()
                .name()
                .to_string();
            for file_map in result.map.values() {
                for res in file_map.values() {
                    print_test_result(
                        res,
                        &module_name,
                        verbose,
                        json,
                        &meta.resolved_project.pkg_dirs,
                    );
                }
            }
        }
    }

    #[instrument(level = "trace", skip(self))]
    pub(crate) fn summary(&self, skipped: usize) -> TestSummary {
        let mut summary = TestSummary {
            skipped,
            ..Default::default()
        };
        for file_map in self.map.values().flat_map(|target| target.map.values()) {
            for case in file_map.values() {
                match case.kind {
                    TestResultKind::Passed => summary.passed += 1,
                    TestResultKind::Unsupported => summary.unsupported += 1,
                    _ => summary.failed += 1,
                }
            }
        }
        summary
    }
}

impl TargetTestResult {
    #[instrument(level = "trace", skip(self, result))]
    pub(crate) fn add(&mut self, file: &str, index: u32, result: TestCaseResult) {
        trace!(file = file, index, kind = ?result.kind, "adding test case result");
        match self.map.get_mut(file) {
            Some(v) => {
                v.insert(index, result);
            }
            None => {
                // We're not using Map::entry(K) because String is not Copy, and
                // it will allocate even if the key is found
                let mut m = IndexMap::new();
                m.insert(index, result);
                self.map.insert(file.to_string(), m);
            }
        }
    }
}

type TestsByFile = IndexMap<String, IndexMap<u32, MbtTestInfo>>;

fn collect_tests_by_file(meta: &MooncGenTestInfo, bench: bool) -> TestsByFile {
    let mut out = TestsByFile::new();
    let lists: Vec<&IndexMap<String, Vec<MbtTestInfo>>> = if bench {
        vec![&meta.with_bench_args_tests]
    } else {
        vec![
            &meta.no_args_tests,
            &meta.with_args_tests,
            &meta.async_tests,
            &meta.async_tests_with_args,
        ]
    };

    for test_list in lists {
        for (file, tests) in test_list {
            let entry = out.entry(file.clone()).or_default();
            for test in tests {
                entry.entry(test.index).or_insert_with(|| test.clone());
            }
        }
    }

    out
}

fn parse_test_driver_record(line: &str) -> anyhow::Result<TestDriverEvent> {
    serde_json_lenient::from_str(line)
        .with_context(|| format!("Failed to parse test driver event: {line}"))
}

fn format_test_identity(
    test: &TestInvocation,
    file: &str,
    index: u32,
    pkg_src: &DiscoverResult,
) -> String {
    let package = pkg_src
        .get_package_id_by_name(&test.args.package)
        .expect("test package must exist");
    let path = pkg_src.get_package(package).root_path.join(file);
    let location = path.display().to_string();
    let Some(info) = test.meta.get(file).and_then(|tests| tests.get(&index)) else {
        return location;
    };
    let location = info
        .line_number
        .map(|line| format!("{location}:{line}"))
        .unwrap_or(location);
    match info.name.as_deref().filter(|name| !name.is_empty()) {
        Some(name) => format!("{location} {name:?}"),
        None => location,
    }
}

fn active_tests_at_exit(test_output: Option<&str>) -> Vec<(String, u32)> {
    let Some(test_output) = test_output else {
        return Vec::new();
    };

    let mut active = IndexMap::<(String, u32), ()>::new();
    for line in test_output.lines().filter(|line| !line.is_empty()) {
        match parse_test_driver_record(line) {
            Ok(TestDriverEvent::Start { file, index, .. }) => {
                active.insert((file, index), ());
            }
            Ok(
                TestDriverEvent::Result { file, index, .. }
                | TestDriverEvent::Unsupported { file, index },
            ) => {
                active.shift_remove(&(file, index));
            }
            Err(err) => {
                warn!(
                    ?err,
                    "failed to parse test driver event while formatting executable failure"
                );
            }
        }
    }
    active.into_keys().collect()
}

fn format_test_executable_failure(
    test: &TestInvocation,
    exit_status: std::process::ExitStatus,
    test_output: Option<&str>,
    pkg_src: &DiscoverResult,
) -> String {
    const MAX_ACTIVE_TESTS_TO_PRINT: usize = 8;

    let mut message = format!(
        "Failed to run the test: {}\nThe test executable exited with {}",
        test.executable.display(),
        exit_status
    );
    let active = active_tests_at_exit(test_output);
    if active.is_empty() {
        return message;
    }

    if active.len() == 1 {
        message.push_str("\nActive test at executable exit:");
    } else {
        message.push_str("\nActive tests at executable exit:");
    }
    for (file, index) in active.iter().take(MAX_ACTIVE_TESTS_TO_PRINT) {
        message.push_str("\n  - ");
        message.push_str(&format_test_identity(test, file, *index, pkg_src));
    }
    if active.len() > MAX_ACTIVE_TESTS_TO_PRINT {
        message.push_str("\n  - ... more");
    }
    message
}

#[instrument(level = "debug", skip(build_meta, filter))]
pub(crate) fn collect_test_outline(
    build_meta: &BuildMeta,
    filter: &TestFilter,
    include_skipped: bool,
    bench: bool,
) -> anyhow::Result<Vec<TestOutlineEntry>> {
    // Outline plans request metadata without executables. Collect it directly
    // rather than requiring the executable/metadata pairs used for test runs.
    let mut metadata = build_meta
        .artifacts
        .iter()
        .filter_map(|(artifact, paths)| match artifact {
            ArtifactKey::GeneratedTestMetadata {
                package,
                target_kind,
            } => Some((
                package.build_target(*target_kind),
                paths
                    .first()
                    .expect("test metadata should resolve to one path"),
            )),
            _ => None,
        })
        .collect::<Vec<_>>();
    metadata.sort_by_key(|(_, path)| *path);
    debug!(count = metadata.len(), "collecting test outline entries");
    let mut entries = Vec::new();

    for (target, path) in metadata {
        let (included, file_filt) = filter.check_package(target);
        if !included {
            continue;
        }

        let meta = MooncGenTestInfo::read(path)?;

        let selection = apply_filter(
            file_filt,
            &meta,
            include_skipped,
            bench,
            filter.name_filter.as_deref(),
            PanicTestSupport::All,
        );

        let mut allowed_indices: IndexMap<String, std::collections::HashSet<u32>> = IndexMap::new();
        for (file, ranges) in selection.file_and_index {
            let entry = allowed_indices.entry(file).or_default();
            for range in ranges {
                entry.extend(range);
            }
        }

        if allowed_indices.values().all(|v| v.is_empty()) {
            continue;
        }

        let tests_by_file = collect_tests_by_file(&meta, bench);
        let pkgname = build_meta
            .resolved_project
            .pkg_dirs
            .get_package(target.package)
            .fqn
            .to_string();
        for (file, tests) in tests_by_file {
            let Some(allowed) = allowed_indices.get(&file) else {
                continue;
            };
            if allowed.is_empty() {
                continue;
            }
            for (index, test) in tests {
                if !allowed.contains(&index) {
                    continue;
                }
                entries.push(TestOutlineEntry {
                    package: pkgname.clone(),
                    file: file.clone(),
                    index,
                    name: test.name,
                    line_number: test.line_number,
                });
            }
        }
    }

    Ok(entries)
}

/// Gather tests executables from the build metadata.
#[instrument(level = "trace", skip(build_meta))]
fn gather_tests(build_meta: &BuildMeta) -> Vec<TestExecutableToRun<'_>> {
    let mut pending: HashMap<BuildTarget, (Option<&Path>, Option<&Path>)> =
        HashMap::with_capacity(build_meta.artifacts.len());
    let mut results = vec![];

    for (artifact, paths) in &build_meta.artifacts {
        let (target, is_executable) = match artifact {
            ArtifactKey::Executable {
                package,
                target_kind,
            } => (package.build_target(*target_kind), true),
            ArtifactKey::GeneratedTestMetadata {
                package,
                target_kind,
            } => (package.build_target(*target_kind), false),
            _ => continue,
        };
        let path = paths
            .first()
            .expect("test result artifacts should resolve to one path");
        trace!(?target, ?artifact, "processing test artifact");

        let (executable, meta) = pending.entry(target).or_insert((None, None));
        if is_executable {
            *executable = Some(path);
        } else {
            *meta = Some(path);
        }

        if let (Some(executable), Some(meta)) = (*executable, *meta) {
            pending.remove(&target);
            debug!(
                target = ?target,
                executable = %executable.display(),
                meta = %meta.display(),
                "assembled test executable"
            );
            results.push(TestExecutableToRun {
                target,
                executable,
                meta,
            });
        }
    }

    // Sort by artifact path -- this is the same as legacy behavior
    results.sort_by_key(|v| v.executable);
    debug!(
        count = results.len(),
        "completed gathering test executables"
    );

    assert_eq!(
        pending.len(),
        0,
        "Some test targets are missing artifacts: {:?}",
        &pending
    );

    results
}

#[derive(Default)]
pub(crate) struct TestInvocations {
    pub(crate) runnable: Vec<TestInvocation>,
    skipped: usize,
    unsupported: ReplaceableTestResults,
}

pub(crate) fn collect_test_invocations(
    build_meta: &BuildMeta,
    filter: &TestFilter,
    include_skipped: bool,
    bench: bool,
    panic_support: PanicTestSupport,
) -> anyhow::Result<TestInvocations> {
    let mut invocations = TestInvocations::default();
    for test in gather_tests(build_meta) {
        let (included, file_filter) = filter.check_package(test.target);
        if !included {
            debug!(target = ?test.target, "skipping test executable due to filter");
            continue;
        }
        let meta = MooncGenTestInfo::read(test.meta)?;
        trace!(path = %test.meta.display(), "loaded test metadata");

        let selection = apply_filter(
            file_filter,
            &meta,
            include_skipped,
            bench,
            filter.name_filter.as_deref(),
            panic_support,
        );
        invocations.skipped += selection.skipped;
        let package = build_meta
            .resolved_project
            .pkg_dirs
            .fqn(test.target.package)
            .to_string();
        for (file, info) in selection.unsupported {
            let index = info.index;
            let result = TestCaseResult {
                kind: TestResultKind::Unsupported,
                raw: Arc::new(TestStatistics::new(&package, &file, &info, String::new())),
                meta: info,
            };
            invocations
                .unsupported
                .map
                .entry(test.target)
                .or_default()
                .add(&file, index, result);
        }
        if selection.file_and_index.is_empty() {
            continue;
        }
        invocations.runnable.push(TestInvocation {
            target: test.target,
            executable: test.executable.to_path_buf(),
            args: TestArgs {
                package,
                file_and_index: selection.file_and_index,
            },
            meta: Arc::new(collect_tests_by_file(&meta, bench)),
            isolated_panic: None,
        });
    }
    Ok(invocations)
}

/// Split each invocation into one invocation per selected case, so that every
/// case gets a freshly started process.
///
/// A test executable runs every case it is given inside one long-lived
/// runtime, which is fine for tests but not for benchmarks: a case that runs
/// second is measured against a runtime that the first case has already
/// warmed, grown and specialized. The effect is large enough to show up as a
/// regression when an unrelated benchmark is added ahead of an existing one.
fn isolate_invocations(invocations: Vec<TestInvocation>) -> Vec<TestInvocation> {
    let mut isolated = Vec::with_capacity(invocations.len());
    for invocation in invocations {
        for case in split_cases(&invocation.args.file_and_index) {
            isolated.push(TestInvocation {
                target: invocation.target,
                executable: invocation.executable.clone(),
                args: TestArgs {
                    package: invocation.args.package.clone(),
                    file_and_index: vec![case],
                },
                meta: Arc::clone(&invocation.meta),
                isolated_panic: None,
            });
        }
    }
    isolated
}

impl TestInvocation {
    /// Give each selected synchronous panic its own process. All other cases
    /// keep sharing the original driver, including across gaps in a file.
    #[allow(clippy::single_range_in_vec_init)]
    fn isolate_native_panics(mut self) -> Vec<Self> {
        let mut isolated = Vec::new();
        for (file, ranges) in &mut self.args.file_and_index {
            let tests = &self.meta[file.as_str()];
            let mut ordinary = Vec::new();
            for range in ranges.drain(..) {
                let mut start = range.start;
                for index in range.clone() {
                    if tests[&index].expects_panic() {
                        if start < index {
                            ordinary.push(start..index);
                        }
                        start = index + 1;
                        isolated.push(Self {
                            target: self.target,
                            executable: self.executable.clone(),
                            args: TestArgs {
                                package: self.args.package.clone(),
                                file_and_index: vec![(file.clone(), vec![index..index + 1])],
                            },
                            meta: Arc::clone(&self.meta),
                            isolated_panic: Some((file.clone(), index)),
                        });
                    }
                }
                if start < range.end {
                    ordinary.push(start..range.end);
                }
            }
            *ranges = ordinary;
        }
        self.args
            .file_and_index
            .retain(|(_, ranges)| !ranges.is_empty());
        if !self.args.file_and_index.is_empty() {
            isolated.insert(0, self);
        }
        isolated
    }
}

/// Expand a case filter into one single-case filter per selected case. Files
/// with nothing selected drop out.
// The one-element range vectors are the point here: each returned filter
// selects exactly one case.
#[allow(clippy::single_range_in_vec_init)]
fn split_cases(
    file_and_index: &[(String, Vec<std::ops::Range<u32>>)],
) -> Vec<(String, Vec<std::ops::Range<u32>>)> {
    let mut cases = Vec::new();
    for (file, ranges) in file_and_index {
        for range in ranges {
            for index in range.clone() {
                cases.push((file.clone(), vec![index..index + 1]));
            }
        }
    }
    cases
}

#[instrument(level = "debug", skip(ctx, test))]
async fn run_one_test_executable(
    ctx: &TestRunCtx,
    test: &TestInvocation,
) -> Result<TargetTestResult, anyhow::Error> {
    anyhow::ensure!(!super::shutdown_requested(), "Test execution interrupted");
    let package = ctx
        .build_meta
        .resolved_project
        .pkg_dirs
        .get_package(test.target.package);
    let fqn = &package.fqn;
    let module_root = &ctx.build_meta.resolved_project.module_dirs[package.module];
    let executable = if test.executable.is_absolute() {
        test.executable.clone()
    } else {
        ctx.source_dir.join(&test.executable)
    };

    let mut prepared = super::runtime::TestCommand::new(
        crate::run::ExecutionMode::from(ctx.build_meta.target_backend()),
        &executable,
        &test.args,
        ctx.moonrun_policy.as_deref(),
    )?;
    let cmd = prepared.command_mut().current_dir(module_root);
    let mut cov_cap = mk_coverage_capture();
    let mut test_cap = make_test_capture();
    let mut diagnostics = if test.isolated_panic.is_some() {
        // An expected native panic may print a full backtrace. Spool arbitrary
        // child stderr until we know whether to show it, without holding it in RAM.
        Some(tokio::fs::File::from_std(tempfile::tempfile()?))
    } else {
        None
    };
    if ctx.user_log.is_enabled(log::Level::Info) {
        ctx.user_log
            .info(crate::dry_run::format_dry_run_command(cmd, &ctx.source_dir));
    }
    info!(package = %test.args.package, executable = %test.executable.display(), "launching test executable");

    let mut stderr = tokio::io::stderr();
    let output: &mut (dyn tokio::io::AsyncWrite + Unpin + Send) = match &mut diagnostics {
        Some(file) => file,
        None => &mut stderr,
    };
    let exit_status = prepared
        .run(&mut cov_cap, &mut test_cap, output)
        .await
        .with_context(|| format!("Failed to run test for {fqn} {:?}", test.target.kind))?;
    debug!(?exit_status, "test process finished");
    let test_output = test_cap.finish();

    anyhow::ensure!(!super::shutdown_requested(), "Test execution interrupted");
    // Only the isolated child's matching start, with no terminal event, can
    // attribute process termination to a test. Feed it through normal grading.
    let process_panic = test.isolated_panic.as_ref().and_then(|(file, index)| {
        match parse_test_driver_record(test_output.as_deref()?.trim()).ok()? {
            TestDriverEvent::Start {
                file: started,
                index: i,
                ..
            } if &started == file && i == *index => Some(TestDriverEvent::Result {
                file: started,
                index: i,
                outcome: DriverResultOutcome::Panic,
                message: String::new(),
            }),
            _ => None,
        }
    });
    if let Some(mut stderr) = diagnostics
        && (process_panic.is_none() || ctx.user_log.is_enabled(log::Level::Info))
    {
        use tokio::io::AsyncSeekExt;
        stderr.rewind().await?;
        tokio::io::copy(&mut stderr, &mut tokio::io::stderr()).await?;
    }
    if !exit_status.success() && process_panic.is_none() {
        #[cfg(windows)]
        if is_windows_app_control_block(&exit_status) {
            anyhow::bail!(
                "Windows App Control/Device Guard blocked generated executable. Disable Smart App Control, use audit mode, or sign/allow generated executables.\nExecutable: {}\nExit status: {}",
                test.executable.display(),
                exit_status
            );
        }

        anyhow::bail!(
            "{}",
            format_test_executable_failure(
                test,
                exit_status,
                test_output.as_deref(),
                &ctx.build_meta.resolved_project.pkg_dirs,
            )
        );
    }

    handle_finished_coverage(&ctx.target_dir, cov_cap)?;

    let events = test_output
        .as_deref()
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.is_empty())
        .map(parse_test_driver_record)
        .chain(process_panic.map(Ok));
    let result = parse_test_results(
        &test.meta,
        events,
        &test.args.package,
        &ctx.build_meta.resolved_project.pkg_dirs,
    )
    .with_context(|| {
        format!(
            "Failed to parse test results for {fqn} {:?}",
            test.target.kind
        )
    })?;
    // Exit status zero also covers process.exit(0) and native startup exits.
    // Every selected case owes a result, including unsupported cases.
    for (file, ranges) in &test.args.file_and_index {
        for index in ranges.iter().cloned().flatten() {
            if !result
                .map
                .get(file)
                .is_some_and(|cases| cases.contains_key(&index))
            {
                let packages = &ctx.build_meta.resolved_project.pkg_dirs;
                anyhow::bail!(
                    "{}\nThe test executable exited without reporting a result for {}",
                    format_test_executable_failure(
                        test,
                        exit_status,
                        test_output.as_deref(),
                        packages
                    ),
                    format_test_identity(test, file, index, packages)
                );
            }
        }
    }
    Ok(result)
}

fn mk_coverage_capture() -> SectionCapture<'static> {
    SectionCapture::new(
        MOON_COVERAGE_DELIMITER_BEGIN,
        MOON_COVERAGE_DELIMITER_END,
        true,
    )
}

#[cfg(windows)]
fn is_windows_app_control_block(exit_status: &std::process::ExitStatus) -> bool {
    exit_status.code() == Some(4551)
}

fn make_test_capture() -> SectionCapture<'static> {
    SectionCapture::new(MOON_TEST_DELIMITER_BEGIN, MOON_TEST_DELIMITER_END, false)
}

#[instrument(level = "trace", skip(cap))]
fn handle_finished_coverage(target_dir: &Path, cap: SectionCapture) -> anyhow::Result<()> {
    if let Some(coverage_output) = cap.finish() {
        let time = chrono::Local::now().timestamp_micros();
        let rnd = rand::random::<u32>();

        // Note: maybe we should choose another filename?
        let filename = target_dir.join(format!("moonbit_coverage_{time}_{rnd:08x}.txt"));

        std::fs::write(&filename, coverage_output).context(format!(
            "failed to write coverage result to {}",
            filename.to_string_lossy()
        ))?;
        info!(path = %filename.display(), "wrote coverage report");
    } else {
        trace!("no coverage output captured");
    }
    Ok(())
}

#[instrument(level = "debug", skip(meta, events, pkg_src))]
fn parse_test_results(
    meta: &TestsByFile,
    events: impl IntoIterator<Item = anyhow::Result<TestDriverEvent>>,
    package: &str,
    pkg_src: &DiscoverResult,
) -> anyhow::Result<TargetTestResult> {
    // Actual handling of each test case result
    let mut res = TargetTestResult::default();
    // TODO: Drop start tracking once all supported Moonrun versions tag guest failures.
    let mut typed_starts = HashSet::new();
    for event in events {
        let (file, index, message, outcome) = match event? {
            TestDriverEvent::Start {
                file,
                index,
                typed_results,
            } => {
                if typed_results {
                    typed_starts.insert((file, index));
                }
                continue;
            }
            TestDriverEvent::Unsupported { file, index } => (file, index, String::new(), None),
            TestDriverEvent::Result {
                file,
                index,
                message,
                outcome,
            } => {
                let case = (file, index);
                let typed_driver = typed_starts.remove(&case);
                // This driver tags every result it emits. An untagged result for
                // its active case can only be a guest failure from an older Moonrun.
                let outcome = match outcome {
                    DriverResultOutcome::Unspecified if typed_driver => DriverResultOutcome::Panic,
                    outcome => outcome,
                };
                (case.0, case.1, message, Some(outcome))
            }
        };

        if res
            .map
            .get(&file)
            .is_some_and(|cases| cases.contains_key(&index))
        {
            warn!(%file, index, "ignoring duplicate test result");
            continue;
        }
        let meta = meta.get(&file).and_then(|v| v.get(&index));
        let Some(meta) = meta else {
            warn!("Failed to find test metadata for {file} index {index}");
            continue;
        };
        let stat = TestStatistics::new(package, &file, meta, message);
        let result_kind = match outcome {
            None => TestResultKind::Unsupported,
            Some(outcome) => parse_one_test_result(&stat, meta.expects_panic(), outcome, pkg_src)?,
        };
        trace!(file = %stat.filename, index, kind = ?result_kind, "parsed test case");
        let stat = Arc::new(stat);
        let case_result = TestCaseResult {
            kind: result_kind,
            raw: Arc::clone(&stat),
            meta: meta.clone(),
        };
        res.add(&stat.filename, index, case_result);
    }

    debug!(files = res.map.len(), "parsed all test results");

    Ok(res)
}

fn parse_one_test_result(
    result: &TestStatistics,
    expects_panic: bool,
    outcome: DriverResultOutcome,
    pkg_src: &DiscoverResult,
) -> anyhow::Result<TestResultKind> {
    use TestResultKind::*;

    let res = if expects_panic {
        match outcome {
            DriverResultOutcome::Panic => Passed,
            DriverResultOutcome::Return => ExpectPanic,
            DriverResultOutcome::Error | DriverResultOutcome::Unspecified => Failed,
        }
    } else if matches!(outcome, DriverResultOutcome::Panic) {
        RuntimeError
    } else if result.message.starts_with(EXPECT_FAILED) {
        ExpectTestFailed
    } else if result.message.starts_with(SNAPSHOT_TESTING) {
        // FIXME: file access HERE?!
        if expect::snapshot_eq(pkg_src, result)
            .with_context(|| format!("Failed to read snapshot for {}", result.test_name))?
        {
            Passed
        } else {
            SnapshotTestFailed
        }
    } else if result.message.starts_with(RUNTIME_ERROR) || result.message.starts_with(ERROR) {
        RuntimeError
    } else if result.message.starts_with(BATCHBENCH) || result.message.is_empty() {
        Passed
    } else {
        Failed
    };
    Ok(res)
}

#[cfg(test)]
mod tests {
    use std::{
        convert::Infallible,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    };

    #[test]
    fn untagged_guest_failure_requires_a_matching_typed_start() {
        use super::TestResultKind::{Failed, Passed};
        let meta = serde_json::from_value(serde_json::json!({
            "no_args_tests": {"test.mbt": [
                {"index": 0, "func": "trap", "name": "panic trap"},
                {"index": 1, "func": "raise", "name": "panic raised error"}
            ]},
            "with_args_tests": {}
        }))
        .unwrap();
        // Both records have the same payload. Only the first case started in a
        // driver that would have explicitly tagged a raised MoonBit error.
        let events = r#"{"type":"start","file":"test.mbt","index":0,"typed_results":true}
{"type":"start","file":"test.mbt","index":1}
{"type":"result","file":"test.mbt","index":1,"message":"failure"}
{"type":"result","file":"test.mbt","index":0,"message":"failure"}"#;
        let results = super::parse_test_results(
            &super::collect_tests_by_file(&meta, false),
            events.lines().map(super::parse_test_driver_record),
            "pkg",
            &Default::default(),
        )
        .unwrap();
        let cases = &results.map["test.mbt"];
        assert!(matches!(cases[&0].kind, Passed));
        assert!(matches!(cases[&1].kind, Failed));
    }

    async fn assert_started_before_release(parallelism: usize, expected_started: usize) {
        let (started_tx, mut started_rx) = tokio::sync::mpsc::unbounded_channel();
        let release = Arc::new(tokio::sync::Semaphore::new(0));
        let job_release = Arc::clone(&release);
        let run = tokio::spawn(super::run_with_parallelism(
            (0..2).map(move |_| {
                let started = started_tx.clone();
                let release = Arc::clone(&job_release);
                async move {
                    started.send(()).unwrap();
                    release.acquire().await.unwrap().forget();
                    Ok::<_, Infallible>(())
                }
            }),
            parallelism,
        ));
        for _ in 0..expected_started {
            assert_eq!(
                tokio::time::timeout(Duration::from_secs(5), started_rx.recv())
                    .await
                    .unwrap(),
                Some(())
            );
        }
        if expected_started < 2 {
            assert!(
                tokio::time::timeout(Duration::from_millis(100), started_rx.recv())
                    .await
                    .is_err()
            );
        }
        release.add_permits(2);
        assert_eq!(run.await.unwrap().unwrap().len(), 2);
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn isolation_gives_every_selected_case_its_own_run() {
        let selected = vec![
            ("a.mbt".to_string(), vec![0..2, 5..6]),
            ("b.mbt".to_string(), vec![]),
            ("c.mbt".to_string(), vec![3..4]),
        ];

        assert_eq!(
            super::split_cases(&selected),
            vec![
                ("a.mbt".to_string(), vec![0..1]),
                ("a.mbt".to_string(), vec![1..2]),
                ("a.mbt".to_string(), vec![5..6]),
                ("c.mbt".to_string(), vec![3..4]),
            ]
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn test_execution_respects_parallelism() {
        assert_started_before_release(0, 1).await;
        assert_started_before_release(1, 1).await;
        assert_started_before_release(2, 2).await;
        assert_started_before_release(8, 2).await;
        assert_started_before_release(usize::MAX, 2).await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn test_execution_is_parallel_by_default() {
        let parallelism = super::resolve_test_parallelism(false, None, false);
        let available = moonbuild::execution::resolve_parallelism(None);
        assert_eq!(parallelism, available);
        assert_started_before_release(parallelism, available.min(2)).await;
    }

    #[test]
    fn explicit_job_limits_and_sequential_benchmarks() {
        for bench in [false, true] {
            assert_eq!(super::resolve_test_parallelism(true, None, bench), 1);
            assert_eq!(super::resolve_test_parallelism(true, Some(8), bench), 1);
            assert_eq!(super::resolve_test_parallelism(false, Some(0), bench), 1);
            assert_eq!(super::resolve_test_parallelism(false, Some(1), bench), 1);
            assert_eq!(super::resolve_test_parallelism(false, Some(2), bench), 2);
        }
        assert_eq!(super::resolve_test_parallelism(false, None, true), 1);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn parallel_execution_preserves_invocation_order() {
        let release = Arc::new(tokio::sync::Notify::new());
        let run = super::run_with_parallelism(
            (0..3).map(|index| {
                let release = Arc::clone(&release);
                async move {
                    match index {
                        0 => release.notified().await,
                        // Item 2 must fill item 1's freed slot while item 0 is
                        // still pending; completed results must not hold slots.
                        2 => release.notify_one(),
                        _ => {}
                    }
                    Ok::<_, Infallible>(index)
                }
            }),
            2,
        );
        let results = tokio::time::timeout(Duration::from_secs(5), run)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(results, [0, 1, 2]);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn execution_drains_running_work_after_an_error() {
        let finished = Arc::new(AtomicUsize::new(0));
        let results = super::run_with_parallelism(
            (0..3).map(|index| {
                let finished = Arc::clone(&finished);
                async move {
                    if index == 0 {
                        return Err("failed");
                    }
                    tokio::task::yield_now().await;
                    finished.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                }
            }),
            2,
        )
        .await;
        assert_eq!(results, Err("failed"));
        assert_eq!(finished.load(Ordering::Relaxed), 2);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn serial_execution_stops_on_the_first_error() {
        let started = Arc::new(AtomicUsize::new(0));
        let results = super::run_with_parallelism(
            (0..3).map(|_| {
                let started = Arc::clone(&started);
                async move {
                    started.fetch_add(1, Ordering::Relaxed);
                    Err::<(), _>("failed")
                }
            }),
            1,
        )
        .await;
        assert_eq!(results, Err("failed"));
        assert_eq!(started.load(Ordering::Relaxed), 1);
    }
}
