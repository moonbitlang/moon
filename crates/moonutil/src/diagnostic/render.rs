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

//! Unicode source positions and terminal frames shared by manifest and compiler diagnostics.

use std::io::{self, Write};

use super::{Diagnostic, Pos};
use crate::error_code_docs::get_error_code_doc;
use ariadne::Fmt;
use log::warn;

pub struct DiagnosticSource {
    display_filename: String,
    source: ariadne::Source,
    line_offsets: Vec<usize>,
}

impl DiagnosticSource {
    pub fn new(display_filename: String, content: String) -> Self {
        // Compiler columns and Ariadne spans count Unicode scalar values.
        // Only LF starts a compiler line; Ariadne also recognizes other
        // separators, so its line table cannot replace this index.
        let line_offsets = std::iter::once(0)
            .chain(
                content
                    .chars()
                    .enumerate()
                    .filter_map(|(offset, ch)| (ch == '\n').then_some(offset + 1)),
            )
            .collect();
        Self {
            display_filename,
            source: ariadne::Source::from(content),
            line_offsets,
        }
    }

    pub fn display_filename(&self) -> &str {
        &self.display_filename
    }

    pub fn text(&self) -> &str {
        self.source.text()
    }

    pub fn calculate_offset(&self, position: &Pos) -> Option<usize> {
        let line_offset = self.line_offsets.get(position.line.checked_sub(1)?)?;
        let offset = line_offset.checked_add(position.column.checked_sub(1)?)?;
        (offset <= self.source.len()).then_some(offset)
    }
}

impl Diagnostic {
    pub(crate) fn render_manifest_warning(
        &self,
        source: &str,
        color: bool,
        writer: &mut dyn Write,
    ) -> io::Result<()> {
        let source = DiagnosticSource::new(self.path.clone(), source.to_owned());
        let start = source
            .calculate_offset(&self.loc.start)
            .expect("manifest start is in parsed source");
        let end = source
            .calculate_offset(&self.loc.end)
            .expect("manifest end is in parsed source");
        self.render_source(&source, start..end, color, false, writer)
    }

    pub fn render_source(
        &self,
        source: &DiagnosticSource,
        span: std::ops::Range<usize>,
        use_fancy: bool,
        explain: bool,
        writer: &mut dyn Write,
    ) -> io::Result<()> {
        let (kind, color) = self.get_level_and_color();
        let display_filename = &source.display_filename;

        let mut report_builder = ariadne::Report::build(kind, (display_filename, span.clone()))
            .with_label(
                ariadne::Label::new((display_filename, span))
                    .with_message((&self.message).fg(color))
                    .with_color(color),
            );

        if explain {
            let error_code_doc = get_error_code_doc(&self.formatted_error_code());
            if let Some(doc) = error_code_doc {
                report_builder = report_builder.with_help(doc.fg(color));
            } else {
                warn!(
                    "Failed to get doc for error code: {}",
                    self.formatted_error_code()
                );
            }
        } else {
            report_builder =
                report_builder.with_message(format!("[{}]", self.formatted_error_code()).fg(color));
        }

        if !use_fancy {
            report_builder =
                report_builder.with_config(ariadne::Config::default().with_color(false));
        }

        report_builder
            .finish()
            .write((display_filename, &source.source), writer)
    }

    pub fn get_level_and_color(&self) -> (ariadne::ReportKind<'static>, ariadne::Color) {
        if self.level == "error" {
            (ariadne::ReportKind::Error, ariadne::Color::Red)
        } else if self.level == "warning" {
            (ariadne::ReportKind::Warning, ariadne::Color::BrightYellow)
        } else {
            (ariadne::ReportKind::Advice, ariadne::Color::Blue)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn render_source_propagates_writer_failure() {
        let diagnostic = Diagnostic::warning(
            std::path::Path::new("moon.pkg"),
            Pos { line: 1, column: 1 }..Pos { line: 1, column: 5 },
            27,
            "test warning".into(),
        );
        let mut full: &mut [u8] = &mut [];
        let error = diagnostic
            .render_manifest_warning("link", false, &mut full)
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WriteZero);
    }

    #[test]
    fn diagnostic_positions_use_unicode_scalar_columns_and_lf_lines() {
        let source =
            DiagnosticSource::new("source.mbt".to_owned(), "é🦀\r\nx\u{2028}z\n".to_owned());
        for (line, col, offset) in [(1, 1, 0), (1, 3, 2), (2, 1, 4), (2, 3, 6), (3, 1, 8)] {
            assert_eq!(
                source.calculate_offset(&Pos { line, column: col }),
                Some(offset)
            );
        }
        for (line, col) in [(0, 1), (1, 0), (4, 1), (3, 2), (1, usize::MAX)] {
            assert_eq!(source.calculate_offset(&Pos { line, column: col }), None);
        }
        let empty = DiagnosticSource::new("empty.mbt".to_owned(), String::new());
        assert_eq!(empty.calculate_offset(&Pos { line: 1, column: 1 }), Some(0));
    }
}
