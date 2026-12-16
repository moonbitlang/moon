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

//! Format-independent positions in original source text.

use std::{
    fmt,
    ops::Range,
    path::PathBuf,
    sync::{Arc, OnceLock},
};

/// One-based position in the original source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Pos {
    /// LF and CRLF each start a new line.
    pub line: usize,
    /// Column in Unicode scalar values.
    pub column: usize,
}

/// Half-open range in source coordinates.
pub type Loc = Range<Pos>;

/// Half-open UTF-8 byte range in the original input.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Span {
    pub bytes: Range<usize>,
}

impl Span {
    /// For a single error against borrowed input. Retained inputs share
    /// their index through [`SourceText::loc`].
    pub fn loc(&self, source: &str) -> Loc {
        LineIndex::new(&source[..self.bytes.end]).loc(source, self)
    }
}

/// An immutable source snapshot. Cloning the owning `Arc` shares the index
/// across diagnostics, even after the file on disk has changed.
pub struct SourceText {
    text: String,
    lines: OnceLock<LineIndex>,
}

impl SourceText {
    pub fn shared(text: impl Into<String>) -> Arc<Self> {
        Arc::new(Self {
            text: text.into(),
            lines: OnceLock::new(),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    fn index(&self) -> &LineIndex {
        self.lines.get_or_init(|| LineIndex::new(&self.text))
    }

    /// Check characters in source order, recording line starts in the same pass.
    /// A cached index saves the allocation, but never bypasses the caller's checks.
    pub fn validate_and_index<E>(
        &self,
        mut check: impl FnMut(usize, char) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut chars = self.text.char_indices();
        if self.lines.get().is_some() {
            return chars.try_for_each(|(offset, ch)| check(offset, ch));
        }
        let mut starts = vec![0];
        for (offset, ch) in chars {
            check(offset, ch)?;
            if ch == '\n' {
                starts.push(offset + 1);
            }
        }
        self.lines.get_or_init(|| LineIndex { starts });
        Ok(())
    }

    pub fn loc(&self, span: &Span) -> Loc {
        self.index().loc(&self.text, span)
    }

    /// Resolve an external range, rejecting invalid positions and reversed edits.
    pub fn span(&self, loc: Loc) -> Option<Span> {
        let index = self.index();
        let start = index.offset(&self.text, loc.start)?;
        let end = index.offset(&self.text, loc.end)?;
        (start <= end).then_some(Span { bytes: start..end })
    }
}

// Resolving a position must not change a declaration's equality or debug output.
impl PartialEq for SourceText {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for SourceText {}

impl fmt::Debug for SourceText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.text.fmt(f)
    }
}

struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    fn new(text: &str) -> Self {
        // Keep the empty final line after a trailing LF for EOF diagnostics.
        let starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(offset, _)| offset + 1))
            .collect();
        Self { starts }
    }

    fn loc(&self, text: &str, span: &Span) -> Loc {
        let position = |offset| {
            let line = self.starts.partition_point(|&start| start <= offset);
            let column = text[self.starts[line - 1]..offset].chars().count() + 1;
            Pos { line, column }
        };
        position(span.bytes.start)..position(span.bytes.end)
    }

    fn offset(&self, text: &str, pos: Pos) -> Option<usize> {
        let line = pos.line.checked_sub(1)?;
        let start = *self.starts.get(line)?;
        // A position may sit just past the last character, never inside CRLF.
        let content = match self.starts.get(line + 1) {
            Some(&next) => {
                let content = &text[start..next - 1];
                content.strip_suffix('\r').unwrap_or(content)
            }
            None => &text[start..],
        };
        let column = pos.column.checked_sub(1)?;
        let offset = content
            .char_indices()
            .map(|(i, _)| i)
            .chain([content.len()])
            .nth(column)?;
        Some(start + offset)
    }
}

/// A source file and, when known, a range within the text that was parsed.
/// Absence of a range denotes a file-level location, not a synthetic zero span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLocation {
    pub file: PathBuf,
    pub span: Option<Span>,
    /// The original text used to compute the range, when retained by its reader.
    /// Sharing it keeps a location usable after discovery returns or the file changes.
    pub source_text: Option<Arc<SourceText>>,
}

#[test]
fn retained_input_builds_one_index_only_when_asked_for_positions() {
    let text = "前😀\r\n\té\n";
    let source = SourceText::shared(text);
    let other = Arc::clone(&source);
    let span = Span { bytes: 3..12 };
    assert_eq!(&source.as_str()[span.bytes.clone()], "😀\r\n\té");
    assert!(source.lines.get().is_none());
    assert_eq!(
        source.loc(&span),
        Pos { line: 1, column: 2 }..Pos { line: 2, column: 3 }
    );
    let starts = source.lines.get().unwrap().starts.as_ptr();
    let eof = Span {
        bytes: text.len()..text.len(),
    };
    let end = Pos { line: 3, column: 1 };
    assert_eq!(other.loc(&eof), end..end);
    assert_eq!(starts, other.lines.get().unwrap().starts.as_ptr());
    assert_eq!(source, SourceText::shared(text));
}

#[test]
fn validation_publishes_only_complete_indexes_and_still_runs_on_cached_input() {
    let source = SourceText::shared("猫\r\n!\n");
    let reject_bang = |offset, ch| if ch == '!' { Err(offset) } else { Ok(()) };
    assert_eq!(source.validate_and_index(reject_bang), Err(5));
    assert!(source.lines.get().is_none());

    source.validate_and_index(|_, _| Ok::<_, ()>(())).unwrap();
    assert_eq!(source.lines.get().unwrap().starts, [0, 5, 7]);
    assert_eq!(source.validate_and_index(reject_bang), Err(5));
}

#[test]
fn source_ranges_round_trip_at_every_valid_position() {
    for text in ["", "😀\ré", "前😀\r\n\té\n\n"] {
        let source = SourceText::shared(text);
        for offset in text.char_indices().map(|(i, _)| i).chain([text.len()]) {
            let span = Span {
                bytes: offset..text.len(),
            };
            let loc = source.loc(&span);
            if text[..offset].ends_with('\r') && text[offset..].starts_with('\n') {
                assert_eq!(source.span(loc), None);
            } else {
                assert_eq!(source.span(loc), Some(span));
            }
        }
    }
}
