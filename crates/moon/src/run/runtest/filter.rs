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

use std::{collections::BTreeSet, ops::Range, str::FromStr};

use crate::test_metadata::{MbtTestInfo, MooncGenTestInfo};
use indexmap::IndexMap;
use moonbuild_rupes_recta::{
    cond_comp::FileTestKind,
    model::{BuildTarget, PackageId, TargetKind},
};

#[derive(Debug, Clone, Copy, Hash)]
pub(crate) struct TestIndexRange {
    start: u32,
    end: u32,
}

impl TestIndexRange {
    pub(crate) fn from_single(index: u32) -> Result<Self, TestIndexRangeParseError> {
        let end = index
            .checked_add(1)
            .ok_or(TestIndexRangeParseError::EndOverflow)?;
        Ok(Self { start: index, end })
    }

    fn as_range(self) -> std::ops::Range<u32> {
        self.start..self.end
    }
}

#[derive(Debug, thiserror::Error, Clone)]
pub(crate) enum TestIndexRangeParseError {
    #[error("index is empty")]
    Empty,
    #[error("missing range start")]
    MissingStart,
    #[error("missing range end")]
    MissingEnd,
    #[error("invalid number `{0}`")]
    InvalidNumber(String),
    #[error("range end must be greater than start")]
    InvalidRange,
    #[error("range end overflows u32")]
    EndOverflow,
}

impl FromStr for TestIndexRange {
    type Err = TestIndexRangeParseError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let s = input.trim();
        if s.is_empty() {
            return Err(TestIndexRangeParseError::Empty);
        }

        if s.contains("..") {
            return Err(TestIndexRangeParseError::InvalidRange);
        }

        if let Some((start, end)) = s.split_once('-') {
            if end.contains('-') {
                return Err(TestIndexRangeParseError::InvalidRange);
            }
            let start = parse_index_bound(start, TestIndexRangeParseError::MissingStart)?;
            let end = parse_index_bound(end, TestIndexRangeParseError::MissingEnd)?;
            if start >= end {
                return Err(TestIndexRangeParseError::InvalidRange);
            }
            return Ok(Self { start, end });
        }

        let start = parse_index_bound(s, TestIndexRangeParseError::Empty)?;
        TestIndexRange::from_single(start)
    }
}

fn parse_index_bound(
    s: &str,
    empty_error: TestIndexRangeParseError,
) -> Result<u32, TestIndexRangeParseError> {
    if s.is_empty() {
        return Err(empty_error);
    }
    s.parse::<u32>()
        .map_err(|_| TestIndexRangeParseError::InvalidNumber(s.to_string()))
}

/// Glob pattern matching supporting `*` (any sequence), `?` (any single character),
/// and other glob patterns. Uses the `globset` crate for robust matching.
enum GlobPatternMatcher<'a> {
    Compiled(globset::GlobMatcher),
    Literal(&'a str),
}

impl<'a> GlobPatternMatcher<'a> {
    fn new(pattern: &'a str) -> Self {
        use globset::GlobBuilder;
        let glob = GlobBuilder::new(pattern)
            .case_insensitive(false)
            .literal_separator(false)
            .build();
        match glob {
            Ok(glob) => Self::Compiled(glob.compile_matcher()),
            // If pattern is invalid, fall back to literal comparison
            Err(_) => Self::Literal(pattern),
        }
    }

    fn is_match(&self, text: &str) -> bool {
        match self {
            Self::Compiled(matcher) => matcher.is_match(text),
            Self::Literal(pattern) => pattern == &text,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum TestIndex {
    /// A regular test block, i.e. `test { ... }`
    Regular(TestIndexRange),
    /// A doctest block after `///`
    DocTest(TestIndexRange),
}

impl TestIndex {
    pub(crate) fn range(self) -> TestIndexRange {
        match self {
            TestIndex::Regular(v) | TestIndex::DocTest(v) => v,
        }
    }
}

/// Leaf-level filter over test indices within a file.
///
/// Notice that we have distinguished between different kinds of tests in
/// [`PackageFilter`], and files within a single kind of test have only one
/// numbering sequence, so there's no need to distinguish between regular tests
/// and doc tests here.
#[derive(Default, Clone)]
pub(crate) struct IndexFilter {
    singles: BTreeSet<u32>,
    ranges: Vec<Range<u32>>,
}

impl IndexFilter {
    pub(crate) fn insert_index(&mut self, index: u32) {
        self.singles.insert(index);
    }

    pub(crate) fn insert_range(&mut self, range: TestIndexRange) {
        self.ranges.push(range.as_range());
    }

    pub(crate) fn contains(&self, index: u32) -> bool {
        if self.singles.contains(&index) {
            return true;
        }
        self.ranges.iter().any(|r| r.contains(&index))
    }
}

impl std::fmt::Debug for IndexFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.ranges.is_empty() {
            return f.debug_tuple("IndexFilter").field(&self.singles).finish();
        }
        if self.singles.is_empty() {
            return f
                .debug_struct("IndexFilter")
                .field("ranges", &self.ranges)
                .finish();
        }
        f.debug_struct("IndexFilter")
            .field("singles", &self.singles)
            .field("ranges", &self.ranges)
            .finish()
    }
}

/// File-level filter within a package.
/// - Key: file path (exact match).
/// - Value:
///   - None => wildcard (all indices allowed in that file).
///   - Some(IndexFilter) => only the indices listed are allowed.
#[derive(Default, Debug, Clone)]
pub(crate) struct FileFilter(pub IndexMap<String, Option<IndexFilter>>);

/// Package-level filter for a module.
/// - Key: package full name (exact match).
/// - Value:
///   - None => wildcard (all files and indices under the package are allowed).
///   - Some(FileFilter) => only listed files/indices are allowed.
#[derive(Default, Debug, Clone)]
pub(crate) struct PackageFilter(pub IndexMap<BuildTarget, Option<FileFilter>>);

/// Root filter used by the test runner.
/// `filter == None` means no restriction (allow everything).
#[derive(Default, Debug, Clone)]
pub(crate) struct TestFilter {
    pub filter: Option<PackageFilter>,
    /// Glob pattern to filter tests by name
    pub name_filter: Option<String>,
}

impl TestFilter {
    /// Mutably add one optional path (package, file, index) into the filter.
    ///
    /// A broader wildcard overwrites narrower entries:
    /// - (pkg, None, _) => package wildcard; discards any file/index subfilters
    /// - (pkg, Some(file), None) => file wildcard; discards any index set for that file
    /// - (pkg, Some(file), Some(index)) => adds that index unless the path is already wildcarded
    pub(crate) fn add_one(
        &mut self,
        pkg: Option<BuildTarget>,
        file: Option<&str>,
        index: Option<TestIndexRange>,
    ) {
        if let Some(pkg) = pkg {
            let pf = self.filter.get_or_insert_with(Default::default);
            pf.add_one(pkg, file, index);
        } else {
            self.filter = None; // Global wildcard, drop existing ones.
        }
    }

    /// Like [`Self::add_one`], but automatically determines which test
    /// target of the package to use based on the file name and index.
    pub(crate) fn add_autodetermine_target(
        &mut self,
        pkg: PackageId,
        file: Option<&str>,
        index: Option<TestIndex>,
    ) {
        if let Some(file) = file {
            let kind = moonbuild_rupes_recta::cond_comp::get_file_test_kind_full(file);
            let targets: &[TargetKind] = match (kind, index) {
                // A regular source file should be tested for both its inline
                // tests and doc tests
                (FileTestKind::NoTest, None) => &[TargetKind::InlineTest, TargetKind::BlackboxTest],
                // Specific test/doctest indices
                (FileTestKind::NoTest, Some(TestIndex::Regular(_))) => &[TargetKind::InlineTest],
                (FileTestKind::NoTest, Some(TestIndex::DocTest(_))) => &[TargetKind::BlackboxTest],
                // Others are just direct mappings
                (FileTestKind::Whitebox, Some(TestIndex::Regular(_)) | None) => {
                    &[TargetKind::WhiteboxTest]
                }
                (FileTestKind::Blackbox, Some(TestIndex::Regular(_)) | None) => {
                    &[TargetKind::BlackboxTest]
                }
                // No doc tests for test files
                (FileTestKind::Whitebox | FileTestKind::Blackbox, Some(TestIndex::DocTest(_))) => {
                    &[]
                }
            };
            for &target in targets {
                self.add_one(
                    Some(pkg.build_target(target)),
                    Some(file),
                    index.map(TestIndex::range),
                );
            }
        } else {
            // No file wildcard, test for all targets
            for &target in TargetKind::all_tests() {
                self.add_one(
                    Some(pkg.build_target(target)),
                    None,
                    index.map(TestIndex::range),
                );
            }
        }
    }

    /// Check package-level membership.
    ///
    /// Returns (is_in_filter, next-level filter to check if any):
    /// - Top-level None => (true, None) i.e., no more checks needed (global wildcard).
    /// - Absent package => (false, None).
    /// - Present with None => (true, None) (package wildcard).
    /// - Present with Some(FileFilter) => (true, Some(FileFilter)).
    #[must_use]
    pub(crate) fn check_package(&self, package: BuildTarget) -> (bool, Option<&FileFilter>) {
        match &self.filter {
            None => (true, None),
            Some(pf) => match pf.0.get(&package) {
                None => (false, None),
                Some(None) => (true, None),
                Some(Some(ff)) => (true, Some(ff)),
            },
        }
    }
}

/// Package-level helpers for constructing filters.
impl PackageFilter {
    pub(crate) fn add_one(
        &mut self,
        pkg: BuildTarget,
        file: Option<&str>,
        index: Option<TestIndexRange>,
    ) {
        if let Some(v) = self.0.get_mut(&pkg) {
            match (file, v) {
                (None, v) => *v = None, // wildcard package, nothing more to do
                (Some(_), None) => {}   // already wildcarded
                (Some(f), Some(ff)) => {
                    ff.add_one(f, index);
                }
            }
        } else {
            let v = if let Some(f) = file {
                let mut ff = FileFilter::default();
                ff.add_one(f, index);
                Some(ff)
            } else {
                None // wildcard package
            };
            self.0.insert(pkg, v);
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl FileFilter {
    pub(crate) fn add_one(&mut self, file: &str, index: Option<TestIndexRange>) {
        if let Some(v) = self.0.get_mut(file) {
            match (index, v) {
                (None, v) => *v = None,
                (Some(_), None) => {} // already wildcarded
                (Some(i), Some(ixf)) => {
                    if i.end == i.start + 1 {
                        ixf.insert_index(i.start);
                    } else {
                        ixf.insert_range(i);
                    }
                }
            }
        } else {
            self.0.insert(
                file.to_string(),
                index.map(|i| {
                    let mut ixf = IndexFilter::default();
                    if i.end == i.start + 1 {
                        ixf.insert_index(i.start);
                    } else {
                        ixf.insert_range(i);
                    }
                    ixf
                }),
            );
        }
    }
}

/// Group selected test indices into consecutive ranges. Skipped tests can leave
/// gaps, so the ranges must preserve the actual indices from test metadata.
fn indices_to_ranges(mut indices: Vec<u32>) -> Vec<std::ops::Range<u32>> {
    if indices.is_empty() {
        return vec![];
    }

    indices.sort_unstable();
    let mut ranges = vec![];
    let mut start = indices[0];
    let mut end = indices[0] + 1;

    for &index in &indices[1..] {
        if index == end {
            // Consecutive index, extend current range
            end = index + 1;
        } else {
            // Gap found, close current range and start new one
            ranges.push(start..end);
            start = index;
            end = index + 1;
        }
    }

    // Push the final range
    ranges.push(start..end);
    ranges
}

fn all_ranges(
    infos: &[MbtTestInfo],
    include_skipped: bool,
    name_matcher: Option<&GlobPatternMatcher<'_>>,
) -> Vec<Range<u32>> {
    // Use actual indices from test metadata instead of assuming contiguous 0..max_index
    let actual_indices: Vec<u32> = infos
        .iter()
        .filter(|t| include_skipped || !t.has_skip())
        .filter(|t| match (name_matcher, &t.name) {
            (Some(matcher), Some(name)) => matcher.is_match(name),
            (Some(_), None) => false,
            (None, _) => true,
        })
        .map(|t| t.index)
        .collect();
    indices_to_ranges(actual_indices)
}

/// Append files with selected tests, omitting empty metadata groups and files
/// whose tests are all excluded by the filters.
pub(crate) fn apply_filter(
    file_filt: Option<&FileFilter>,
    meta: &MooncGenTestInfo,
    files_and_index: &mut Vec<(String, Vec<std::ops::Range<u32>>)>,
    include_skipped: bool,
    bench: bool,
    name_filter: Option<&str>,
) {
    let name_matcher = name_filter.map(GlobPatternMatcher::new);
    let lists = if bench {
        vec![&meta.with_bench_args_tests]
    } else {
        vec![
            &meta.no_args_tests,
            &meta.with_args_tests,
            &meta.async_tests,
            &meta.async_tests_with_args,
        ]
    };

    match file_filt {
        // If there is no file filter, we can simply add all files and indices
        None => {
            for test_list in lists {
                for (filename, test_infos) in test_list {
                    let this_file_index =
                        all_ranges(test_infos, include_skipped, name_matcher.as_ref());
                    if !this_file_index.is_empty() {
                        files_and_index.push((filename.clone(), this_file_index));
                    }
                }
            }
        }

        // If there is a list of files to filter, we can only access these files
        Some(filt) => {
            for (k, v) in &filt.0 {
                let mut this_file_index = vec![];
                // Filter files from lists
                for test_list in &lists {
                    if let Some(tests) = test_list.get(k) {
                        match v {
                            None => {
                                // Wildcard, add all indices
                                this_file_index.extend(all_ranges(
                                    tests,
                                    include_skipped,
                                    name_matcher.as_ref(),
                                ));
                            }
                            Some(ixf) => {
                                for t in tests {
                                    if ixf.contains(t.index) {
                                        // Apply name filter for specific index selection
                                        let name_matches = match (name_matcher.as_ref(), &t.name) {
                                            (Some(matcher), Some(name)) => matcher.is_match(name),
                                            (Some(_), None) => false,
                                            (None, _) => true,
                                        };
                                        if name_matches {
                                            // Explicit index selection ignores `#skip`.
                                            // Merge in traversal order to preserve execution order
                                            // across test kinds, including repeated indices.
                                            match this_file_index.last_mut() {
                                                Some(range) if range.end == t.index => {
                                                    range.end = t.index + 1;
                                                }
                                                _ => this_file_index.push(t.index..t.index + 1),
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if !this_file_index.is_empty() {
                    files_and_index.push((k.clone(), this_file_index));
                }
            }
        }
    }
}

#[cfg(test)]
mod test {
    use super::{GlobPatternMatcher, TestIndexRange, indices_to_ranges};
    use crate::test_metadata::{MbtTestInfo, MooncGenTestInfo};
    use expect_test::expect;

    #[test]
    fn test_indices_to_ranges() {
        // Test empty input
        assert_eq!(indices_to_ranges(vec![]), vec![]);

        // Test single index
        assert_eq!(indices_to_ranges(vec![5]), vec![5..6]);

        // Test contiguous range
        assert_eq!(indices_to_ranges(vec![0, 1, 2, 3]), vec![0..4]);

        // Test non-contiguous indices (the main problem we're solving)
        assert_eq!(
            indices_to_ranges(vec![0, 2, 5, 6, 7, 10]),
            vec![0..1, 2..3, 5..8, 10..11]
        );

        // Test unsorted input (should still work)
        assert_eq!(
            indices_to_ranges(vec![10, 0, 7, 5, 6, 2]),
            vec![0..1, 2..3, 5..8, 10..11]
        );

        // Test large gap
        assert_eq!(
            indices_to_ranges(vec![1, 100, 101, 1000]),
            vec![1..2, 100..102, 1000..1001]
        );
    }

    fn glob_match(pattern: &str, text: &str) -> bool {
        GlobPatternMatcher::new(pattern).is_match(text)
    }

    fn example_meta() -> MooncGenTestInfo {
        MooncGenTestInfo {
            no_args_tests: [
                (
                    "file1.mbt".into(),
                    vec![
                        MbtTestInfo {
                            index: 0,
                            func: "test_zero".into(),
                            name: Some("zero".into()),
                            line_number: Some(10),
                            attrs: vec![],
                        },
                        MbtTestInfo {
                            index: 1,
                            func: "test_one".into(),
                            name: Some("one".into()),
                            line_number: Some(20),
                            attrs: vec![],
                        },
                        // Noncontiguous index to demonstrate gaps (e.g., missing 1..3)
                        MbtTestInfo {
                            index: 4,
                            func: "test_four".into(),
                            name: Some("four".into()),
                            line_number: Some(40),
                            attrs: vec![],
                        },
                    ],
                ),
                (
                    "file2.mbt".into(),
                    vec![MbtTestInfo {
                        index: 2,
                        func: "test_two".into(),
                        name: Some("two".into()),
                        line_number: Some(30),
                        attrs: vec![],
                    }],
                ),
                (
                    "doc_tests.mbt".into(),
                    vec![
                        MbtTestInfo {
                            index: 0,
                            func: "doctest_0".into(),
                            name: Some("doctest a".into()),
                            line_number: Some(5),
                            attrs: vec![],
                        },
                        MbtTestInfo {
                            index: 1,
                            func: "doctest_1".into(),
                            name: Some("doctest b".into()),
                            line_number: Some(15),
                            attrs: vec![],
                        },
                    ],
                ),
            ]
            .into_iter()
            .collect(),
            // Note: "file1.mbt" also appears here to demonstrate the same file
            // having tests in both no_args and with_args lists.
            with_args_tests: [
                (
                    "file1.mbt".into(),
                    vec![MbtTestInfo {
                        index: 2,
                        func: "file1_with_args".into(),
                        name: Some("file1 param".into()),
                        line_number: Some(25),
                        attrs: vec![],
                    }],
                ),
                ("my_file.mbt".into(), vec![]),
                (
                    "param_file.mbt".into(),
                    vec![MbtTestInfo {
                        index: 0,
                        func: "param_test".into(),
                        name: Some("param".into()),
                        line_number: Some(12),
                        attrs: vec![],
                    }],
                ),
            ]
            .into_iter()
            .collect(),
            with_bench_args_tests: Default::default(),
            async_tests: Default::default(),
            async_tests_with_args: Default::default(),
        }
    }

    #[test]
    fn test_no_file_filter() {
        let meta = example_meta();
        let mut out = vec![];
        super::apply_filter(None, &meta, &mut out, false, false, None);

        expect![[r#"[("file1.mbt", [0..2, 4..5]), ("file2.mbt", [2..3]), ("doc_tests.mbt", [0..2]), ("file1.mbt", [2..3]), ("param_file.mbt", [0..1])]"#]]
        .assert_eq(&format!("{:?}", out));
    }

    #[test]
    fn test_many_files_selection_fits_windows_command_line() {
        let mut meta = example_meta();
        let template = meta.no_args_tests["file1.mbt"][0].clone();
        // Twice the issue's 200-file reproduction, beyond the JSON payload limit.
        let names: Vec<_> = (1..=400)
            .map(|i| format!("a_fairly_long_descriptive_test_file_name_number_{i:03}_test.mbt"))
            .collect();
        meta.no_args_tests = names
            .iter()
            .map(|name| (name.clone(), vec![template.clone()]))
            .collect();
        // The compiler lists files in every test-kind section, even when empty.
        let empty_files: indexmap::IndexMap<_, _> =
            names.iter().map(|name| (name.clone(), vec![])).collect();
        meta.with_args_tests = empty_files.clone();
        meta.async_tests = empty_files.clone();
        meta.async_tests_with_args = empty_files;

        let mut file_and_index = vec![];
        super::apply_filter(None, &meta, &mut file_and_index, false, false, None);
        let args = crate::run::runtime::TestArgs {
            package: "repro/manyfiles".into(),
            file_and_index,
        };
        for mode in [
            crate::run::ExecutionMode::MoonRun,
            crate::run::ExecutionMode::Node,
            crate::run::ExecutionMode::Native,
        ] {
            let artifact = std::path::Path::new("manyfiles.test");
            let (command, response_file) =
                crate::run::runtime::test_command(mode, artifact, &args, None).unwrap();
            if matches!(mode, crate::run::ExecutionMode::MoonRun) {
                let path = response_file.as_ref().unwrap();
                let mut at_file = std::ffi::OsString::from("@");
                at_file.push(path);
                assert_eq!(command.get_args().collect::<Vec<_>>(), [at_file]);
                let content = std::fs::read_to_string(path).unwrap();
                assert_eq!(
                    moonutil::shlex::split_native_args(&content).unwrap(),
                    [
                        format!("--test-args={}", args.to_cli_args()),
                        "manyfiles.test".into(),
                        "--".into()
                    ]
                );
            } else {
                assert!(response_file.is_none());
            }
            let argv: Vec<_> = std::iter::once(command.get_program())
                .chain(command.get_args())
                .map(|arg| arg.to_string_lossy())
                .collect();
            let quoted = moonutil::shlex::join_windows(argv.iter().map(|arg| arg.as_ref()));
            // Reserve one UTF-16 code unit for the terminating NUL.
            assert!(quoted.encode_utf16().count() < 32767);
        }
    }

    #[test]
    fn test_file_filter_wildcard_single_file() {
        let meta = example_meta();
        let mut ff = super::FileFilter::default();
        // Wildcard for a single file should include all indices from both no_args and with_args lists for that file
        ff.add_one("file1.mbt", None);

        expect![[r#"FileFilter({"file1.mbt": None})"#]].assert_eq(&format!("{:?}", ff));

        let mut out = vec![];
        super::apply_filter(Some(&ff), &meta, &mut out, false, false, None);

        expect![[r#"[("file1.mbt", [0..2, 4..5, 2..3])]"#]].assert_eq(&format!("{:?}", out));
    }

    #[test]
    fn test_file_filter_specific_indices_single_file() {
        let meta = example_meta();
        let mut ff = super::FileFilter::default();
        // Only allow specific indices for file1.mbt; others should be excluded
        ff.add_one("file1.mbt", Some(TestIndexRange::from_single(1).unwrap()));
        ff.add_one("file1.mbt", Some(TestIndexRange::from_single(4).unwrap()));

        expect![[r#"FileFilter({"file1.mbt": Some(IndexFilter({1, 4}))})"#]]
            .assert_eq(&format!("{:?}", ff));

        let mut out = vec![];
        super::apply_filter(Some(&ff), &meta, &mut out, false, false, None);

        expect![[r#"[("file1.mbt", [1..2, 4..5])]"#]].assert_eq(&format!("{:?}", out));
    }

    #[test]
    fn test_file_filter_index_range() {
        let meta = example_meta();
        let mut ff = super::FileFilter::default();
        ff.add_one("file1.mbt", Some(TestIndexRange { start: 0, end: 2 }));

        expect![[r#"FileFilter({"file1.mbt": Some(IndexFilter { ranges: [0..2] })})"#]]
            .assert_eq(&format!("{:?}", ff));

        let mut out = vec![];
        super::apply_filter(Some(&ff), &meta, &mut out, false, false, None);
        expect![[r#"[("file1.mbt", [0..2])]"#]].assert_eq(&format!("{:?}", out));
    }

    #[test]
    fn test_file_filter_large_index_range() {
        let mut meta = example_meta();
        let template = meta.no_args_tests["file1.mbt"][0].clone();
        meta.no_args_tests.insert(
            "file1.mbt".into(),
            (0..3000)
                .map(|index| MbtTestInfo {
                    index,
                    ..template.clone()
                })
                .collect(),
        );
        meta.with_args_tests.clear();
        let mut ff = super::FileFilter::default();
        ff.add_one(
            "file1.mbt",
            Some(TestIndexRange {
                start: 0,
                end: 3000,
            }),
        );

        let mut out = vec![];
        super::apply_filter(Some(&ff), &meta, &mut out, false, false, None);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].1.len(), 1);
        assert_eq!(out[0].1[0], 0..3000);
    }

    #[test]
    fn test_file_filter_coalescing_preserves_order_and_repeated_indices() {
        let mut meta = example_meta();
        let template = meta.no_args_tests["file1.mbt"][0].clone();
        meta.no_args_tests.insert(
            "file1.mbt".into(),
            [7, 8, 11, 7, 8, 9, 2, 3]
                .into_iter()
                .map(|index| MbtTestInfo {
                    index,
                    ..template.clone()
                })
                .collect(),
        );
        // The with-args section also selects index 2, after the no-args section.
        let mut ff = super::FileFilter::default();
        ff.add_one("file1.mbt", Some(TestIndexRange { start: 0, end: 12 }));

        let mut out = vec![];
        super::apply_filter(Some(&ff), &meta, &mut out, false, false, None);
        expect![[r#"[("file1.mbt", [7..9, 11..12, 7..10, 2..4, 2..3])]"#]]
            .assert_eq(&format!("{:?}", out));
    }

    #[test]
    fn test_file_filter_multiple_files_mixed() {
        let meta = example_meta();
        let mut ff = super::FileFilter::default();

        // Mixed: specific indices for one file, wildcard for another, and a with-args file with a single allowed index
        ff.add_one("file1.mbt", Some(TestIndexRange::from_single(0).unwrap())); // allow only index 0 in file1.mbt
        ff.add_one("doc_tests.mbt", None); // allow all in doc_tests.mbt
        ff.add_one(
            "param_file.mbt",
            Some(TestIndexRange::from_single(0).unwrap()),
        ); // allow only index 0 in param_file.mbt

        expect![[r#"FileFilter({"file1.mbt": Some(IndexFilter({0})), "doc_tests.mbt": None, "param_file.mbt": Some(IndexFilter({0}))})"#]]
        .assert_eq(&format!("{:?}", ff));

        let mut out = vec![];
        super::apply_filter(Some(&ff), &meta, &mut out, false, false, None);

        expect![[
            r#"[("file1.mbt", [0..1]), ("doc_tests.mbt", [0..2]), ("param_file.mbt", [0..1])]"#
        ]]
        .assert_eq(&format!("{:?}", out));
    }

    #[test]
    fn test_file_filter_empty_filter_excludes_all() {
        let meta = example_meta();
        let ff = super::FileFilter::default(); // no files listed => exclude everything

        expect!["FileFilter({})"].assert_eq(&format!("{:?}", ff));

        let mut out = vec![];
        super::apply_filter(Some(&ff), &meta, &mut out, false, false, None);

        expect!["[]"].assert_eq(&format!("{:?}", out));
    }

    #[test]
    fn test_file_filter_wildcard_file_with_no_tests() {
        let meta = example_meta();
        let mut ff = super::FileFilter::default();
        // my_file.mbt exists in metadata but has no tests to select.
        ff.add_one("my_file.mbt", None);

        expect![[r#"FileFilter({"my_file.mbt": None})"#]].assert_eq(&format!("{:?}", ff));

        let mut out = vec![];
        super::apply_filter(Some(&ff), &meta, &mut out, false, false, None);

        expect!["[]"].assert_eq(&format!("{:?}", out));
    }

    #[test]
    fn test_file_filter_excludes_unmatched_indices() {
        let meta = example_meta();
        let mut ff = super::FileFilter::default();
        ff.add_one("file1.mbt", Some(TestIndexRange::from_single(99).unwrap()));
        ff.add_one("param_file.mbt", None);

        let mut out = vec![];
        super::apply_filter(Some(&ff), &meta, &mut out, false, false, None);

        expect![[r#"[("param_file.mbt", [0..1])]"#]].assert_eq(&format!("{:?}", out));
    }

    #[test]
    fn test_glob_match_basic() {
        // Exact match
        assert!(glob_match("hello", "hello"));
        assert!(!glob_match("hello", "world"));

        // Wildcard *
        assert!(glob_match("*", "anything"));
        assert!(glob_match("test_*", "test_add"));
        assert!(glob_match("test_*", "test_"));
        assert!(!glob_match("test_*", "test"));
        assert!(glob_match("*_test", "unit_test"));
        assert!(glob_match("*parse*", "test_parse_json"));

        // Wildcard ?
        assert!(glob_match("test_?", "test_a"));
        assert!(!glob_match("test_?", "test_ab"));
        assert!(!glob_match("test_?", "test_"));
        assert!(glob_match("t?st", "test"));
        assert!(glob_match("t?st", "tost"));

        // Combined
        assert!(glob_match("*_?", "test_a"));
        assert!(glob_match("t*t_?", "test_a"));
        assert!(glob_match("t*t_?", "tt_a"));
    }

    #[test]
    fn test_name_filter_with_pattern() {
        let meta = example_meta();
        let mut out = vec![];
        // Filter by name pattern - should match tests with 'o' in name
        super::apply_filter(None, &meta, &mut out, false, false, Some("*o*"));

        // Tests with names containing 'o': zero (0), one (1), four (4), two (2), doctest a (0), doctest b (1)
        // Note: file1 param (index 2) has name "file1 param" which doesn't match "*o*"
        expect![[
            r#"[("file1.mbt", [0..2, 4..5]), ("file2.mbt", [2..3]), ("doc_tests.mbt", [0..2])]"#
        ]]
        .assert_eq(&format!("{:?}", out));
    }
}
