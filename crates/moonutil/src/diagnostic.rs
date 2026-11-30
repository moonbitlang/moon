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

//! Source diagnostics shared by the manifest reader and compiler output.

mod render;
pub use crate::moon_pkg::Pos;
pub use render::DiagnosticSource;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
pub struct Diagnostic {
    pub path: String,
    pub loc: Loc,
    pub level: String,
    pub message: String,
    pub error_code: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd)]
pub struct Loc {
    pub start: Pos,
    pub end: Pos,
}

impl Loc {
    fn zero() -> Self {
        Self {
            start: Pos { line: 0, column: 0 },
            end: Pos { line: 0, column: 0 },
        }
    }

    fn parse_span(text: &str) -> Option<Self> {
        let (start, end) = text.split_once('-')?;

        Some(Self {
            start: Pos::parse(start)?,
            end: Pos::parse(end)?,
        })
    }

    pub fn as_range(&self) -> (&Pos, &Pos) {
        (&self.start, &self.end)
    }
}

impl std::fmt::Display for Loc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{}-{}:{}",
            self.start.line, self.start.column, self.end.line, self.end.column
        )
    }
}

impl Serialize for Loc {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Loc {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        if text.is_empty() {
            return Ok(Self::zero());
        }
        let loc = Self::parse_span(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("invalid location: {text}")))?;
        Ok(loc)
    }
}

impl Pos {
    fn parse(text: &str) -> Option<Self> {
        let (line, col) = text.split_once(':')?;
        Some(Self {
            line: line.parse::<usize>().ok()?,
            column: col.parse::<usize>().ok()?,
        })
    }
}

impl From<crate::moon_pkg::Loc> for Loc {
    fn from(range: crate::moon_pkg::Loc) -> Self {
        Self {
            start: range.start,
            end: range.end,
        }
    }
}

impl From<&crate::manifest::ManifestFieldError> for Diagnostic {
    fn from(error: &crate::manifest::ManifestFieldError) -> Self {
        let mut declarations = error.declarations.iter();
        let path = error.path.to_string_lossy();
        Self {
            path: path.to_string(),
            loc: declarations
                .next()
                .map_or_else(Loc::zero, |(_, span)| span.loc.clone().into()),
            level: "error".into(),
            message: error.message.clone(),
            error_code: error.error_code,
            children: declarations
                .map(|(key, span)| Self {
                    path: path.to_string(),
                    loc: span.loc.clone().into(),
                    level: "info".into(),
                    message: format!("`{key}` declared here"),
                    error_code: error.error_code,
                    children: Vec::new(),
                })
                .collect(),
        }
    }
}

impl Diagnostic {
    /// Only the outer diagnostic is a protocol message. Its children are plain records.
    pub fn as_message(&self) -> impl Serialize + '_ {
        #[derive(Serialize)]
        #[serde(tag = "$message_type", rename_all = "lowercase")]
        enum Message<'a> {
            Diagnostic(&'a Diagnostic),
        }
        Message::Diagnostic(self)
    }

    pub fn warning(
        path: &std::path::Path,
        range: std::ops::Range<Pos>,
        error_code: u32,
        message: String,
    ) -> Self {
        Self {
            path: path.to_string_lossy().into_owned(),
            loc: range.into(),
            level: "warning".to_owned(),
            message,
            error_code,
            children: Vec::new(),
        }
    }

    pub fn formatted_error_code(&self) -> String {
        format!("{:04}", self.error_code)
    }
}

/// The style to render diagnostics in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OutputStyle {
    /// The human-readable raw format directly from `moonc`
    Raw,
    /// Source code snippets with colors and formatting, rendered from JSON
    Fancy,
    /// Machine-readable output in JSON
    Json,
}

impl OutputStyle {
    /// Whether the output style requires `moonc` to emit JSON diagnostics.
    pub fn needs_moonc_json(&self) -> bool {
        matches!(self, OutputStyle::Fancy | OutputStyle::Json)
    }
}
