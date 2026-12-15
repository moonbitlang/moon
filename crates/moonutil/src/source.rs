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

use std::{ops::Range, path::PathBuf};

/// One-based position in the original source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Pos {
    /// LF and CRLF each start a new line.
    pub line: usize,
    /// Column in Unicode scalar values.
    pub column: usize,
}

impl Pos {
    pub(crate) fn advance(&mut self, text: &str) {
        for ch in text.chars() {
            if ch == '\n' {
                self.line += 1;
                self.column = 1;
            } else {
                self.column += 1;
            }
        }
    }
}

/// Half-open range in source coordinates.
pub type Loc = Range<Pos>;

/// The same half-open source range in UTF-8 bytes and in line/column coordinates.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Span {
    pub bytes: Range<usize>,
    pub loc: Loc,
}

impl Span {
    /// Resolve a byte range against the original input, including any prefix
    /// outside the parsed region (e.g. the shebang of an `.mbtx` script).
    pub fn loc(&self, source: &str) -> Loc {
        let mut start = Pos { line: 1, column: 1 };
        start.advance(&source[..self.bytes.start]);
        let mut end = start;
        end.advance(&source[self.bytes.clone()]);
        start..end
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
    pub source_text: Option<std::sync::Arc<String>>,
}
