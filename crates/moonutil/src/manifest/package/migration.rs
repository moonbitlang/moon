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

//! Locate a package-kind migration and its suggested edits in the original source.

use anyhow::Context;

use super::PackageManifestWarning;
use crate::{
    diagnostic::{ManifestEdit, ManifestFix},
    moon_pkg::{Dsl, FieldLocation},
    package::PackageKind,
    source::{Pos, Span},
};

pub(super) struct Migration {
    pub keys: &'static [&'static str],
    pub message: String,
    pub fix: Option<Fix>,
}

pub(super) enum Fix {
    Remove(&'static str),
    DeclareKind {
        kind: PackageKind,
        title: &'static str,
    },
}

impl Migration {
    pub(super) fn warning(
        self,
        dsl: &Dsl,
        source: &str,
        warn_list: Option<&str>,
    ) -> anyhow::Result<PackageManifestWarning> {
        let field = dsl
            .field_locations
            .iter()
            .find(|field| self.keys.contains(&field.name.as_str()))
            .context("missing option key for package kind migration")?;
        Ok(PackageManifestWarning::PackageKind {
            source_text: None,
            span: Some(field.key.clone()),
            message: self.message,
            warn_list: warn_list.unwrap_or_default().to_owned(),
            fix: self.fix.and_then(|fix| fix.for_field(source, field)),
        })
    }
}

impl Fix {
    fn for_field(self, source: &str, field: &FieldLocation) -> Option<ManifestFix> {
        let removal = field.removal.as_ref()?;
        let expect = &source[removal.bytes.clone()];
        // A multiline removal may discard a comment between the key and its value.
        if expect.contains('\n') {
            return None;
        }
        let mut edits = vec![ManifestEdit {
            span: removal.clone(),
            expect: expect.to_owned(),
            new_text: String::new(),
        }];
        let title = match self {
            Self::Remove(title) => title,
            Self::DeclareKind { kind, title } => {
                let declaration = format!("pkgtype(kind: \"{}\")", kind.as_str());
                // A sole, single-line option includes its enclosing declaration.
                if removal.bytes.start < field.key.bytes.start {
                    edits[0].new_text = if expect.ends_with(';') {
                        format!("{declaration};")
                    } else {
                        declaration
                    };
                } else {
                    let start = Pos { line: 1, column: 1 };
                    let newline = if source.contains("\r\n") {
                        "\r\n"
                    } else {
                        "\n"
                    };
                    edits.push(ManifestEdit {
                        span: Span {
                            bytes: 0..0,
                            loc: start..start,
                        },
                        expect: String::new(),
                        new_text: format!("{declaration}{newline}"),
                    });
                }
                title
            }
        };
        Some(ManifestFix {
            title: title.into(),
            edits,
        })
    }
}
