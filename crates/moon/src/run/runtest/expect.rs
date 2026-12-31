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

//! Interpret expect/snapshot failures and apply their source updates.

use super::TestStatistics;
use crate::diff::write_diff;
use anstyle::{AnsiColor, Style};
use anyhow::Context;
use base64::Engine;
use colored::Colorize;
use core::fmt;
use moonbuild_rupes_recta::discover::DiscoverResult;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;

#[derive(Debug, Default)]
struct PackagePatch {
    patches: HashMap<String, Vec<BufferExpect>>,
}

#[derive(Debug)]
#[allow(dead_code)]
struct BufferExpect {
    range: line_index::TextRange,
    // only for debug
    line_start: i32,
    col_start: i32,
    line_end: i32,
    col_end: i32,
    // end
    left_padding: Option<String>,
    right_padding: Option<String>,
    // Indicates whether the expect content starts with a left parenthesis `(`
    // immediately following `content=` in the inspect function call.
    #[allow(unused)]
    expect: String,
    actual: String,
    kind: TargetKind,
    mode: Option<String>,
    is_doc_test: bool,
}

// something like array out of bounds, moonbit panic & abort catch by js
pub(super) const ERROR: &str = "Error";
// something like division by zero, overflow, etc.
pub(super) const RUNTIME_ERROR: &str = "RuntimeError";
// control by moonbit
pub(super) const EXPECT_FAILED: &str = "@EXPECT_FAILED ";
pub(super) const SNAPSHOT_TESTING: &str = "@SNAPSHOT_TESTING ";

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum TargetKind {
    Trivial,
    Pipe,
    Call,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Target {
    left_border_line_start: u32,
    left_border_col_start: u32,

    line_start: u32,
    col_start: u32,
    line_end: u32,
    col_end: u32,

    kind: TargetKind,
    expect: String,
    actual: String,
    mode: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
struct LocationJson {
    filename: String,
    start_line: u32,
    start_column: u32,
    end_line: u32,
    end_column: u32,
}

#[derive(Debug, serde::Deserialize)]
struct ExpectFailedRaw {
    loc: LocationJson,
    args_loc: Vec<Option<LocationJson>>,
    expect: Option<String>,
    actual: Option<String>,
    expect_base64: Option<String>,
    actual_base64: Option<String>,
    // Retain validation of this legacy field; the event prefix selects its kind.
    #[serde(rename = "snapshot")]
    _snapshot: Option<bool>,
    mode: Option<String>,
}

impl std::str::FromStr for ExpectFailedRaw {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> anyhow::Result<Self> {
        // FIXME: dude, WTF is happening here?
        let expect_index = s
            .find("\"expect\":")
            .context(format!("expect field not found: {s}"))?;
        let expect_base64_index = s.find("\"expect_base64\":");
        (if let Some(expect_base64_index) = expect_base64_index {
            let s2 = format!("{}{}", &s[..expect_index], &s[expect_base64_index..]);
            serde_json_lenient::from_str(&s2)
        } else {
            serde_json_lenient::from_str(s)
        })
        .context(format!("parse expect test result failed: {s}"))
    }
}

fn parse_snapshot_result(
    pkg_src: &DiscoverResult,
    output: &TestStatistics,
) -> anyhow::Result<SnapshotResult> {
    let json_str = &output.message[SNAPSHOT_TESTING.len()..];
    let efr = ExpectFailedRaw::from_str(json_str)
        .context(format!("parse snapshot test result failed: {json_str}"))?;
    let loc = efr.loc.resolve(pkg_src, &output.package);
    Ok(SnapshotResult {
        loc,
        expect_file: PathBuf::from(efr.expect.unwrap_or_default()),
        actual: efr.actual.unwrap_or_default(),
    })
}

#[derive(Debug)]
struct SnapshotResult {
    loc: Location,
    expect_file: PathBuf,
    actual: String,
}

#[derive(Debug)]
struct Location {
    filename: String,
    line_start: u32,
    col_start: u32,
    line_end: u32,
    col_end: u32,
}

impl Location {
    fn ahead(&self, other: &Location) -> bool {
        (self.line_start, self.col_start, self.line_end, self.col_end)
            < (
                other.line_start,
                other.col_start,
                other.line_end,
                other.col_end,
            )
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "{}:{}:{}-{}:{}",
            self.filename,
            self.line_start + 1,
            self.col_start + 1,
            self.line_end + 1,
            self.col_end + 1,
        )
    }
}

#[derive(Debug)]
struct Replace {
    // inspect(1234)
    // ^............^
    loc: Location,

    // "1234"
    actual: String,
    // inspect(1234)
    //          ^..^
    actual_loc: Location,

    expect: String,
    expect_loc: Option<Location>,

    mode: Option<String>,
}

impl Replace {
    fn guess_target(&self) -> Target {
        // trivial case where content is provided, we can get precise location
        if let Some(loc) = &self.expect_loc {
            Target {
                left_border_line_start: self.loc.line_start,
                left_border_col_start: self.loc.col_start,
                line_start: loc.line_start,
                col_start: loc.col_start,
                line_end: loc.line_end,
                col_end: loc.col_end,
                kind: TargetKind::Trivial,
                expect: self.expect.clone(),
                actual: self.actual.clone(),
                mode: self.mode.clone(),
            }
        } else {
            let is_pipe = self.actual_loc.ahead(&self.loc);
            if is_pipe {
                Target {
                    left_border_line_start: self.loc.line_start,
                    left_border_col_start: self.loc.col_start,
                    line_start: self.loc.line_end,
                    col_start: self.loc.col_end - 1,
                    line_end: self.loc.line_end,
                    col_end: self.loc.col_end - 1,
                    kind: TargetKind::Pipe,
                    expect: self.expect.clone(),
                    actual: self.actual.clone(),
                    mode: self.mode.clone(),
                }
            } else {
                // TODO: find comma
                Target {
                    left_border_line_start: self.actual_loc.line_end,
                    left_border_col_start: self.actual_loc.col_end,

                    line_start: self.loc.line_end,
                    col_start: self.loc.col_end - 1,
                    line_end: self.loc.line_end,
                    col_end: self.loc.col_end - 1,
                    kind: TargetKind::Call,
                    expect: self.expect.clone(),
                    actual: self.actual.clone(),
                    mode: self.mode.clone(),
                }
            }
        }
    }
}

fn base64_decode_string_codepoint(s: &str) -> String {
    let buf = base64::prelude::BASE64_STANDARD.decode(s).unwrap();
    let mut s = String::new();
    for i in (0..buf.len()).step_by(4) {
        let c = std::char::from_u32(
            (buf[i] as u32)
                | ((buf[i + 1] as u32) << 8)
                | ((buf[i + 2] as u32) << 16)
                | ((buf[i + 3] as u32) << 24),
        )
        .unwrap_or_else(|| panic!("Error: Invalid Unicode code point detected.\n\
             The following byte sequence does not represent a valid character: {:?}\n\
             The reason this happens may be that you constructed an invalid string in the MoonBit inspect test.\n",
            &buf[i..i + 4]));
        s.push(c);
    }
    s
}

#[test]
fn test_decode() {
    assert_eq!("", base64_decode_string_codepoint(""));
    assert_eq!("a", base64_decode_string_codepoint("YQAAAA=="));
    assert_eq!("ab", base64_decode_string_codepoint("YQAAAGIAAAA="));
    assert_eq!("abc", base64_decode_string_codepoint("YQAAAGIAAABjAAAA"));
    assert_eq!(
        "abcd",
        base64_decode_string_codepoint("YQAAAGIAAABjAAAAZAAAAA==")
    );
    assert_eq!(
        "abcde",
        base64_decode_string_codepoint("YQAAAGIAAABjAAAAZAAAAGUAAAA=")
    );
    assert_eq!("a中", base64_decode_string_codepoint("YQAAAC1OAAA="));
    assert_eq!("a中🤣", base64_decode_string_codepoint("YQAAAC1OAAAj+QEA"));
    assert_eq!(
        "a中🤣a",
        base64_decode_string_codepoint("YQAAAC1OAAAj+QEAYQAAAA==")
    );
    assert_eq!(
        "a中🤣中",
        base64_decode_string_codepoint("YQAAAC1OAAAj+QEALU4AAA==")
    );
}

fn parse_expect_failed_message(
    pkg_src: &DiscoverResult,
    output: &TestStatistics,
) -> anyhow::Result<Replace> {
    let msg = &output.message[EXPECT_FAILED.len()..];
    let j: ExpectFailedRaw = ExpectFailedRaw::from_str(msg)?;
    let locs: Vec<Option<Location>> = j
        .args_loc
        .iter()
        .map(|loc| {
            loc.as_ref()
                .map(|loc| loc.resolve(pkg_src, &output.package))
        })
        .collect();
    if locs.len() != 4 {
        anyhow::bail!(
            "invalid locations {:?}, expect 4, got: {}",
            locs,
            locs.len()
        );
    }
    if locs[0].is_none() {
        // impossible
        anyhow::bail!("the location of first argument cannot be None");
    }
    let loc = j.loc.resolve(pkg_src, &output.package);
    let mut locs_iter = locs.into_iter();
    let actual_loc = locs_iter.next().unwrap().unwrap();
    let expect_loc = locs_iter.next().unwrap();

    let expect = if let Some(base64) = &j.expect_base64 {
        base64_decode_string_codepoint(base64)
    } else {
        j.expect.unwrap_or_default().clone()
    };
    let actual = if let Some(base64) = &j.actual_base64 {
        base64_decode_string_codepoint(base64)
    } else {
        j.actual.unwrap_or_default().clone()
    };

    Ok(Replace {
        loc,
        expect,
        expect_loc,
        actual,
        actual_loc,
        mode: j.mode,
    })
}

impl LocationJson {
    fn resolve(&self, pkg_src: &DiscoverResult, pkg: &str) -> Location {
        let actual_pkg = pkg.strip_suffix("_blackbox_test").unwrap_or(pkg);
        let package = pkg_src
            .get_package_id_by_name(actual_pkg)
            .expect("test package must exist");
        let mut full_path = pkg_src.get_package(package).root_path.clone();
        full_path.push(
            Path::new(&self.filename)
                .file_name()
                .unwrap()
                .to_str()
                .unwrap(),
        );
        Location {
            filename: full_path.display().to_string(),
            line_start: self.start_line - 1,
            col_start: self.start_column - 1,
            line_end: self.end_line - 1,
            col_end: self.end_column - 1,
        }
    }
}

fn collect<'a>(
    pkg_src: &DiscoverResult,
    outputs: impl IntoIterator<Item = &'a TestStatistics>,
) -> anyhow::Result<HashMap<String, BTreeSet<Target>>> {
    let mut targets: HashMap<String, BTreeSet<Target>> = HashMap::new();

    for output in outputs {
        if !output.message.starts_with(EXPECT_FAILED) {
            continue;
        }
        let rep = parse_expect_failed_message(pkg_src, output)?;

        targets
            .entry(rep.loc.filename.clone())
            .or_default()
            .insert(rep.guess_target());
    }
    Ok(targets)
}

fn line_col_to_byte_idx(line_index: &line_index::LineIndex, line: u32, col: u32) -> Option<usize> {
    let offset = line_index.offset(line_index.to_utf8(
        line_index::WideEncoding::Utf32,
        line_index::WideLineCol { line, col },
    )?)?;
    Some(usize::from(offset))
}

fn gen_patch(targets: HashMap<String, BTreeSet<Target>>) -> anyhow::Result<PackagePatch> {
    let mut pp = PackagePatch::default();
    for (filename, targets) in targets.into_iter() {
        let mut file_patches = vec![];
        let content = std::fs::read_to_string(&filename)?;
        let content_chars: Vec<char> = content.chars().collect();
        let line_index = line_index::LineIndex::new(&content);

        let charidx = content
            .char_indices()
            .enumerate()
            .collect::<Vec<(usize, (usize, char))>>();
        let mut byte_offset_to_char_offset = HashMap::new();
        for (i, (j, _c)) in charidx.iter() {
            byte_offset_to_char_offset.insert(*j, *i);
        }

        let lines = content.split('\n').collect::<Vec<&str>>();

        for t in targets.into_iter() {
            let offset_start =
                line_col_to_byte_idx(&line_index, t.line_start, t.col_start).unwrap();
            let offset_start =
                text_size::TextSize::new(byte_offset_to_char_offset[&offset_start] as u32);

            let offset_end = line_col_to_byte_idx(&line_index, t.line_end, t.col_end).unwrap();
            let offset_end =
                text_size::TextSize::new(byte_offset_to_char_offset[&offset_end] as u32);

            let mut rg = line_index::TextRange::new(offset_start, offset_end);

            let (left_padding, right_padding) = match t.kind {
                TargetKind::Trivial => {
                    let mut i = usize::from(offset_start);
                    let left_border_start = line_col_to_byte_idx(
                        &line_index,
                        t.left_border_line_start,
                        t.left_border_col_start,
                    )
                    .unwrap();
                    let left_border_start = byte_offset_to_char_offset[&left_border_start];
                    let mut find_lparen = false;

                    // CR: The left_border_start may be the start position of the `inspect(actual, content="...")` function call.
                    // trying to find the the left parenthesis `(` after the equal sign `=`.
                    while i >= left_border_start {
                        match content_chars[i] {
                            '=' => break,
                            '(' => {
                                find_lparen = true;
                                break;
                            }
                            _ => i -= 1,
                        }
                    }
                    // If the left parenthesis `(` is not found, parentheses need to be
                    // added around the multiline string content.
                    if !find_lparen {
                        (Some("(".to_string()), Some(")".to_string()))
                    } else {
                        (None, None)
                    }
                }
                TargetKind::Pipe => {
                    let mut find_paren = false;
                    let mut i = usize::from(offset_start);
                    let left_border_start = line_col_to_byte_idx(
                        &line_index,
                        t.left_border_line_start,
                        t.left_border_col_start,
                    )
                    .unwrap();
                    let left_border_start = byte_offset_to_char_offset[&left_border_start];

                    while i >= left_border_start {
                        let c = content_chars[i];
                        if c == ')' {
                            find_paren = true;
                            break;
                        }
                        i -= 1;
                    }
                    if find_paren {
                        (Some("content=".to_string()), None)
                    } else {
                        let offset_start =
                            line_col_to_byte_idx(&line_index, t.line_start, t.col_start + 1)
                                .unwrap();

                        let offset_start = text_size::TextSize::new(
                            byte_offset_to_char_offset[&offset_start] as u32,
                        );
                        let offset_end =
                            line_col_to_byte_idx(&line_index, t.line_end, t.col_end + 1).unwrap();

                        let offset_end = text_size::TextSize::new(
                            byte_offset_to_char_offset[&offset_end] as u32,
                        );

                        rg = line_index::TextRange::new(offset_start, offset_end);
                        (Some("(content=".to_string()), Some(")".to_string()))
                    }
                }
                TargetKind::Call => {
                    let mut i = usize::from(offset_start);
                    let left_border_start = line_col_to_byte_idx(
                        &line_index,
                        t.left_border_line_start,
                        t.left_border_col_start,
                    )
                    .unwrap();
                    let left_border_start = byte_offset_to_char_offset[&left_border_start];

                    let mut find_comma = false;
                    let mut find_lparen = false;
                    // CR: This approach is fragile and may fail in edge cases. For example:
                    //
                    // ```
                    //  inspect(123 // ,
                    //  )
                    // ```
                    while i >= left_border_start && !(find_comma && find_lparen) {
                        match content_chars[i] {
                            ',' => find_comma = true,
                            '(' => find_lparen = true,
                            _ => (),
                        }
                        i -= 1
                    }
                    let left_padding = if find_comma {
                        "content=("
                    } else {
                        ", content=("
                    }
                    .to_string();
                    let right_padding = ")".to_string();

                    (Some(left_padding), Some(right_padding))
                }
            };

            let is_doc_test = lines[(t.line_start as usize)..((t.line_end as usize) + 1)]
                .iter()
                .all(|line| line.starts_with("///"));

            // CR: unused loop?
            for line in lines[t.line_start as usize..].iter() {
                if line.trim().ends_with(")?")
                    && !line.trim().starts_with("#|")
                    && !line.trim().starts_with("$|")
                {
                    break;
                }
            }

            file_patches.push(BufferExpect {
                range: rg,
                line_start: t.line_start as i32,
                col_start: t.col_start as i32,
                line_end: t.line_end as i32,
                col_end: t.col_end as i32,
                left_padding,
                right_padding,
                expect: t.expect,
                actual: t.actual,
                kind: t.kind,
                mode: t.mode.clone(),
                is_doc_test,
            });
        }

        pp.patches.insert(filename.to_string(), file_patches);
    }
    Ok(pp)
}

fn push_multi_line_string(
    output: &mut String,
    spaces: usize,
    s: &str,
    prev_char: Option<&char>,
    next_char: Option<&char>,
    is_doc_test: bool,
) {
    let content = push_multi_line_string_internal(spaces, s, prev_char, next_char);
    if !is_doc_test {
        output.push_str(&content);
    } else {
        let lines: Vec<&str> = content.split('\n').collect();
        if !output.ends_with("\n") {
            output.push('\n');
        }
        for (i, line) in lines.iter().enumerate() {
            if line.trim().starts_with("#|") || line.trim().starts_with("$|") {
                let spaces = if i == 0 { 2 } else { 0 };
                output.push_str(&format!("/// {}{}\n", " ".repeat(spaces).as_str(), line));
            }
        }
        output.push_str("/// ");
    }
}

fn to_moonbit_multi_line_string(s: &str) -> String {
    format!("#|{s}")
}

fn push_multi_line_string_internal(
    spaces: usize,
    s: &str,
    prev_char: Option<&char>,
    next_char: Option<&char>,
) -> String {
    let mut output = String::new();
    let lines: Vec<&str> = s.split('\n').collect();
    for (i, line) in lines.iter().enumerate() {
        if i == 0 {
            match prev_char {
                Some('=') | Some('(') => {
                    output.push('\n');
                    output.push_str(" ".repeat(spaces).as_str());
                }
                Some(c) if c.is_alphabetic() => {
                    output.push('\n');
                    output.push_str(" ".repeat(spaces).as_str());
                }
                _ => {}
            }
            output.push_str(&to_moonbit_multi_line_string(line));
        } else {
            match prev_char {
                Some(' ') => {
                    output.push_str(&format!(
                        "{}{}",
                        " ".repeat(spaces.saturating_sub(2)),
                        to_moonbit_multi_line_string(line),
                    ));
                }
                _ => {
                    output.push_str(&format!(
                        "{}{}",
                        " ".repeat(spaces),
                        to_moonbit_multi_line_string(line),
                    ));
                }
            }
        }
        if i == lines.len() - 1 {
            output.push('\n');
            if let Some(')' | ',') = next_char {
                output.push_str(" ".repeat(spaces.saturating_sub(2)).as_str());
            }
        } else {
            output.push('\n');
        }
    }
    output
}

fn apply_patch(pp: &PackagePatch) -> anyhow::Result<()> {
    for (filename, patches) in pp.patches.iter() {
        let content = std::fs::read_to_string(filename)?;
        // TODO: share content_chars with gen_patch
        let content_chars = content.chars().collect::<Vec<char>>();

        let charidx = content
            .char_indices()
            .enumerate()
            .collect::<Vec<(usize, (usize, char))>>();
        let mut char_offset_to_byte_offset = HashMap::new();
        for (i, (j, _c)) in charidx.iter() {
            char_offset_to_byte_offset.insert(*i, *j);
        }

        let lines: Vec<&str> = content.split('\n').collect();
        let line_index = line_index::LineIndex::new(&content);
        let mut output = String::new();
        let mut i = 0u32;
        let mut k = 0usize;
        while k < patches.len() {
            let is_doc_test = patches[k].is_doc_test;
            let patch = &patches[k];
            let start = patch.range.start();
            let end = patch.range.end();
            #[allow(clippy::comparison_chain)]
            if i < u32::from(start) {
                for item in content_chars
                    .iter()
                    .take(usize::from(start))
                    .skip(i as usize)
                {
                    output.push(*item);
                }
                i = u32::from(start);
            } else if i == u32::from(start) {
                // infer indent
                let utf8_start = char_offset_to_byte_offset[&usize::from(start)];
                let start_point = line_index.line_col(text_size::TextSize::new(utf8_start as u32));
                let line = lines[start_point.line as usize];
                let spaces = line.find(|c| c != ' ').unwrap_or(0);

                if let Some(padding) = &patch.left_padding {
                    output.push_str(padding);
                    if patch.kind == TargetKind::Call && patch.actual.contains('\n') {
                        output.push('\n');
                        if !is_doc_test {
                            output.push_str(" ".repeat(spaces + 2).as_str());
                        }
                    }
                }

                match patch.mode.as_deref() {
                    None => {
                        let next_char = content_chars[usize::from(end)..].first();
                        let prev_char = content_chars[..usize::from(start)].last();
                        push_multi_line_string(
                            &mut output,
                            spaces + 2,
                            &patch.actual,
                            prev_char,
                            next_char,
                            is_doc_test,
                        );
                    }
                    Some("json") => {
                        output.push_str(&patch.actual.to_string());
                    }
                    Some(mode) => {
                        anyhow::bail!("unsupported mode: {:?} in expect testing", mode);
                    }
                }

                if let Some(padding) = &patch.right_padding {
                    output.push_str(padding);
                }

                i = u32::from(end);
                k += 1;
            } else {
                anyhow::bail!("unreachable state in expect test, please report this bug");
            }
        }
        if i < content_chars.len() as u32 {
            for item in content_chars.into_iter().skip(i as usize) {
                output.push(item);
            }
        }
        std::fs::write(filename, output)?;
    }

    Ok(())
}

fn normalize_line_endings(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "")
}

fn normalize_lexical_path(path: &Path) -> PathBuf {
    use std::path::Component;

    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(
                    normalized.components().next_back(),
                    Some(Component::Normal(_))
                ) {
                    normalized.pop();
                } else {
                    normalized.push(component.as_os_str());
                }
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn resolve_snapshot_path(source_filename: &str, expect_file: &Path) -> anyhow::Result<PathBuf> {
    let canonical_source = dunce::canonicalize(PathBuf::from(source_filename))
        .with_context(|| format!("Failed to canonicalize test source `{source_filename}`"))?;
    let parent = canonical_source
        .parent()
        .with_context(|| format!("Test source `{source_filename}` has no parent directory"))?;
    Ok(normalize_lexical_path(
        &parent.join("__snapshot__").join(expect_file),
    ))
}

fn format_snapshot_test_label(output: &TestStatistics, loc: &Location) -> String {
    let line = loc.line_start + 1;
    if output.test_name.is_empty() {
        format!("{}:{line} (#{})", output.filename, output.index)
    } else {
        format!("{}:{line} ({:?})", output.filename, output.test_name)
    }
}

#[derive(Debug, Clone)]
struct SnapshotWrite {
    path: PathBuf,
    actual: String,
    test_label: String,
}

fn plan_snapshot_updates(
    all_snapshots: &[SnapshotWrite],
    pending_updates: &[SnapshotWrite],
) -> anyhow::Result<Vec<(PathBuf, String)>> {
    let mut by_path: indexmap::IndexMap<&Path, (String, Vec<&str>, bool)> =
        indexmap::IndexMap::new();
    for snapshot in all_snapshots.iter().chain(pending_updates.iter()) {
        let normalized = normalize_line_endings(&snapshot.actual);
        let entry = by_path
            .entry(snapshot.path.as_path())
            .or_insert_with(|| (normalized.clone(), Vec::new(), false));
        if entry.0 != normalized {
            entry.2 = true;
        }
        if !entry.1.contains(&snapshot.test_label.as_str()) {
            entry.1.push(&snapshot.test_label);
        }
    }

    for (path, (_, labels, has_conflict)) in by_path {
        if has_conflict {
            anyhow::bail!(
                "conflicting snapshot updates for `{}`: tests {} produced different content",
                path.display(),
                labels.join(", "),
            );
        }
    }

    let mut writes: indexmap::IndexMap<PathBuf, String> = indexmap::IndexMap::new();
    for update in pending_updates {
        writes
            .entry(update.path.clone())
            .or_insert_with(|| update.actual.clone());
    }
    Ok(writes.into_iter().collect())
}

pub(super) fn apply_snapshot<'a>(
    pkg_src: &DiscoverResult,
    outputs: impl IntoIterator<Item = &'a TestStatistics>,
    all_outputs: impl IntoIterator<Item = &'a TestStatistics>,
) -> anyhow::Result<()> {
    let collect_writes = |iter: Vec<&'a TestStatistics>| -> anyhow::Result<Vec<SnapshotWrite>> {
        let mut writes = Vec::new();
        for output in iter {
            if !output.message.starts_with(SNAPSHOT_TESTING) {
                continue;
            }
            let snapshot = parse_snapshot_result(pkg_src, output)?;
            let path = resolve_snapshot_path(&snapshot.loc.filename, &snapshot.expect_file)?;
            let test_label = format_snapshot_test_label(output, &snapshot.loc);
            writes.push(SnapshotWrite {
                path,
                actual: snapshot.actual,
                test_label,
            });
        }
        Ok(writes)
    };

    let pending: Vec<&'a TestStatistics> = outputs.into_iter().collect();
    if pending.is_empty() {
        return Ok(());
    }
    let all: Vec<&'a TestStatistics> = all_outputs.into_iter().collect();
    let pending_writes = collect_writes(pending)?;
    let all_writes = collect_writes(all)?;
    let planned = plan_snapshot_updates(&all_writes, &pending_writes)?;

    for (expect_file, actual) in planned {
        if let Some(parent) = expect_file.parent()
            && !parent.exists()
        {
            std::fs::create_dir_all(parent)?;
        }
        let expect = if expect_file.exists() {
            std::fs::read_to_string(&expect_file)?
        } else {
            String::new()
        };
        if actual != expect {
            std::fs::write(&expect_file, actual)?;
        }
    }

    Ok(())
}

pub(super) fn apply_expect<'a>(
    pkg_src: &DiscoverResult,
    messages: impl IntoIterator<Item = &'a TestStatistics>,
) -> anyhow::Result<()> {
    // dbg!(&messages);
    let targets = collect(pkg_src, messages)?;
    // dbg!(&targets);
    let patches = gen_patch(targets)?;
    // dbg!(&patches);
    apply_patch(&patches)?;
    Ok(())
}

/// The context size for unified diff output.
const DIFF_MIN_CTX: usize = 5;

/// The minimum number of lines to trigger chunking in diff output.
///
/// If input strings have fewer lines than this, the entire diff will be shown
/// without chunking.
const MIN_LINES_FOR_CHUNKING: usize = 20;

fn write_diff_header(mut to: impl Write) -> std::io::Result<()> {
    const LABEL_STYLE: Style = Style::new().bold();
    const EXPECTED_STYLE: Style = AnsiColor::Red.on_default();
    const ACTUAL_STYLE: Style = AnsiColor::Green.on_default();

    writeln!(
        to,
        "{LABEL_STYLE}Diff:{LABEL_STYLE:#} ({EXPECTED_STYLE}- expected{EXPECTED_STYLE:#}, {ACTUAL_STYLE}+ actual{ACTUAL_STYLE:#})"
    )
}

pub(super) fn render_expect_fail(
    pkg_src: &DiscoverResult,
    output: &TestStatistics,
) -> anyhow::Result<()> {
    assert!(output.message.starts_with(EXPECT_FAILED));
    let rep = parse_expect_failed_message(pkg_src, output)?;

    if let Some("json") = rep.mode.as_deref() {
        let j_expect = serde_json_lenient::from_str(&rep.expect)?;
        let j_actual = serde_json_lenient::from_str(&rep.actual)?;
        let diffs = json_structural_diff::JsonDiff::diff(&j_expect, &j_actual, false);
        if let Some(diff) = diffs.diff {
            let diffs = json_structural_diff::colorize(&diff, true);
            println!("inspect failed at {}", rep.loc);
            println!("{}", "Diff:".bold());
            println!("{diffs}");
        }
        return Ok(());
    }

    let mut stdout = anstream::stdout().lock();
    writeln!(stdout, "expect test failed at {}", rep.loc)?;
    write_diff_header(&mut stdout)?;
    writeln!(stdout, "----")?;
    write_diff(
        &rep.expect,
        &rep.actual,
        MIN_LINES_FOR_CHUNKING,
        DIFF_MIN_CTX,
        &mut stdout,
    )?;
    writeln!(stdout, "----")?;
    writeln!(stdout)?;

    Ok(())
}

pub(super) fn snapshot_eq(
    pkg_src: &DiscoverResult,
    output: &TestStatistics,
) -> anyhow::Result<bool> {
    assert!(output.message.starts_with(SNAPSHOT_TESTING));
    let snapshot = parse_snapshot_result(pkg_src, output)?;
    let filename = snapshot.loc.filename;
    let actual = snapshot.actual.clone();
    let expect_file = &snapshot.expect_file;
    let expect_file = dunce::canonicalize(PathBuf::from(&filename))
        .unwrap()
        .parent()
        .unwrap()
        .join("__snapshot__")
        .join(expect_file);

    let expect = if expect_file.exists() {
        std::fs::read_to_string(&expect_file)?
    } else {
        "".to_string()
    };
    let eq = normalize_line_endings(&actual) == normalize_line_endings(&expect);
    Ok(eq)
}

pub(super) fn render_snapshot_fail(
    pkg_src: &DiscoverResult,
    output: &TestStatistics,
) -> anyhow::Result<(bool, String, String)> {
    assert!(output.message.starts_with(SNAPSHOT_TESTING));
    let snapshot = parse_snapshot_result(pkg_src, output)?;

    let loc = snapshot.loc;
    let actual = snapshot.actual.clone();
    let expect_file = &snapshot.expect_file;
    let expect_file = dunce::canonicalize(PathBuf::from(&loc.filename))
        .unwrap()
        .parent()
        .unwrap()
        .join("__snapshot__")
        .join(expect_file);

    let expect = if expect_file.exists() {
        std::fs::read_to_string(&expect_file)?
    } else {
        "".to_string()
    };
    let eq = actual == expect;
    if !eq {
        let mut stdout = anstream::stdout().lock();
        writeln!(
            stdout,
            "expect test failed at {}:{}:{}",
            loc.filename,
            loc.line_start + 1,
            loc.col_start + 1
        )?;
        write_diff_header(&mut stdout)?;
        writeln!(stdout, "----")?;
        write_diff(
            &expect,
            &actual,
            MIN_LINES_FOR_CHUNKING,
            DIFF_MIN_CTX,
            &mut stdout,
        )?;
        writeln!(stdout, "----")?;
        writeln!(stdout)?;
    }
    Ok((eq, expect, actual))
}

#[test]
fn test_split() {
    let input = "\n";
    let xs: Vec<&str> = input.split('\n').collect();
    assert_eq!(xs, ["", ""]);

    let input = "\n\n";
    let xs: Vec<&str> = input.split('\n').collect();
    assert_eq!(xs, ["", "", ""]);
}

#[test]
fn test_x() {
    let input = r#"fn actual() -> String {
  "BinOp('+', BinOp('+', Num(1), Num(2)), Num(3))"
}

test {
  inspect(actual(), content="BinOp('+', Num(1), Num(2))")?
}
"#;
    let chars = input.char_indices().collect::<Vec<(usize, char)>>();
    for (i, c) in chars {
        println!("{i}: {c}");
    }
}

#[cfg(test)]
mod snapshot_collision_tests {
    use super::*;

    fn write(path: &str, actual: &str, label: &str) -> SnapshotWrite {
        SnapshotWrite {
            path: normalize_lexical_path(Path::new(path)),
            actual: actual.to_string(),
            test_label: label.to_string(),
        }
    }

    #[test]
    fn rejects_two_pending_tests_writing_different_content() {
        let a = write(
            "/pkg/__snapshot__/shared.txt",
            "1\n",
            "s_test.mbt:1 (\"case0\")",
        );
        let b = write(
            "/pkg/__snapshot__/shared.txt",
            "2\n",
            "s_test.mbt:2 (\"case1\")",
        );
        let err = plan_snapshot_updates(&[a.clone(), b.clone()], &[a, b]).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("conflicting snapshot updates"), "{msg}");
        assert!(msg.contains("shared.txt"), "{msg}");
        assert!(msg.contains("case0"), "{msg}");
        assert!(msg.contains("case1"), "{msg}");
    }

    #[test]
    fn rejects_pending_update_conflicting_with_already_passing_snapshot() {
        let passing = write(
            "/pkg/__snapshot__/shared.txt",
            "1\n",
            "s_test.mbt:1 (\"case0\")",
        );
        let failing = write(
            "/pkg/__snapshot__/shared.txt",
            "2\n",
            "s_test.mbt:2 (\"case1\")",
        );
        let err = plan_snapshot_updates(&[passing, failing.clone()], &[failing]).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("conflicting snapshot updates"), "{msg}");
        assert!(msg.contains("case0") && msg.contains("case1"), "{msg}");
    }

    #[test]
    fn normalizes_equivalent_relative_snapshot_paths() {
        let a = write(
            "/pkg/__snapshot__/./shared.txt",
            "1\n",
            "a_test.mbt:1 (\"case0\")",
        );
        let b = write(
            "/pkg/__snapshot__/sub/../shared.txt",
            "2\n",
            "b_test.mbt:1 (\"case1\")",
        );
        assert_eq!(a.path, b.path);
        let err = plan_snapshot_updates(&[a.clone(), b.clone()], &[a, b]).unwrap_err();
        assert!(err.to_string().contains("conflicting snapshot updates"));
    }

    #[test]
    fn allows_shared_snapshot_with_identical_normalized_content() {
        let a = write(
            "/pkg/__snapshot__/shared.txt",
            "1\r\n",
            "s_test.mbt:1 (\"case0\")",
        );
        let b = write(
            "/pkg/__snapshot__/shared.txt",
            "1\n",
            "s_test.mbt:2 (\"case1\")",
        );
        let planned = plan_snapshot_updates(&[a.clone(), b.clone()], &[a, b]).unwrap();
        assert_eq!(planned.len(), 1);
        assert_eq!(planned[0].0, PathBuf::from("/pkg/__snapshot__/shared.txt"));
    }

    #[test]
    fn allows_distinct_snapshot_paths_with_different_content() {
        let a = write("/pkg/__snapshot__/a.txt", "1\n", "s_test.mbt:1 (\"case0\")");
        let b = write("/pkg/__snapshot__/b.txt", "2\n", "s_test.mbt:2 (\"case1\")");
        let planned = plan_snapshot_updates(&[a.clone(), b.clone()], &[a, b]).unwrap();
        assert_eq!(planned.len(), 2);
    }
}
