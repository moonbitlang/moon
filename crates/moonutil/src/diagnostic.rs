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

//! Package-manifest warnings from discovery and package resolution.

use crate::source::{Loc, SourceText, Span};
use std::{fmt, path::PathBuf, sync::Arc};

pub const DEPRECATED_SYNTAX: u32 = 27;
pub const UNUSED_PACKAGE: u32 = 29;
/// `invalid_moon_pkg_config` in the compiler's diagnostic catalog.
pub const INVALID_MOON_PKG_CONFIG: u32 = 4192;
/// Module and workspace configuration errors.
pub const INVALID_MOON_MOD_CONFIG: u32 = 4212;

#[derive(Debug)]
pub struct ManifestWarning {
    pub code: u32,
    pub path: PathBuf,
    /// Legacy JSON manifests have no token locations.
    pub span: Option<Span>,
    pub source_text: Option<Arc<SourceText>>,
    pub message: String,
    /// Module and package warning options, in precedence order.
    pub warn_list: String,
    pub fix: Option<ManifestFix>,
}

impl ManifestWarning {
    pub fn loc(&self) -> Option<Loc> {
        Some(self.source_text.as_ref()?.loc(self.span.as_ref()?))
    }
}

/// All edits in a manifest fix belong to the manifest that issued it.
#[derive(Debug)]
pub struct ManifestFix {
    pub title: String,
    pub edits: Vec<ManifestEdit>,
}

#[derive(Debug)]
pub struct ManifestEdit {
    pub span: Span,
    pub expect: String,
    pub new_text: String,
}

pub trait DiagnosticReporter: Sync {
    fn report(&self, diagnostic: ManifestWarning) -> anyhow::Result<()>;
}

impl<F> DiagnosticReporter for F
where
    F: Fn(ManifestWarning) -> anyhow::Result<()> + Sync,
{
    fn report(&self, diagnostic: ManifestWarning) -> anyhow::Result<()> {
        self(diagnostic)
    }
}

pub struct IgnoreDiagnostics;
impl DiagnosticReporter for IgnoreDiagnostics {
    fn report(&self, _: ManifestWarning) -> anyhow::Result<()> {
        Ok(())
    }
}

impl DiagnosticReporter for crate::user_log::UserLog {
    fn report(&self, diagnostic: ManifestWarning) -> anyhow::Result<()> {
        self.warn(diagnostic.message);
        Ok(())
    }
}

/// A manifest field validation error with the declarations involved in the check.
#[derive(Debug, Clone, thiserror::Error)]
pub struct ManifestFieldError {
    pub error_code: u32,
    pub message: String,
    pub path: PathBuf,
    pub source_text: Option<Arc<SourceText>>,
    /// The primary key or value followed by related source locations, when available.
    pub declarations: Vec<(ManifestFieldLabel, Span)>,
}

#[derive(Debug, Clone)]
pub enum ManifestFieldLabel {
    Syntax,
    Key(String),
    Value(String),
    ImportPath(String),
    ImportAlias(String),
    DefaultImportAlias(String),
    FirstOverride,
    ConflictingOverride,
}

impl ManifestFieldLabel {
    pub fn name(&self) -> &str {
        match self {
            Self::Syntax => "syntax",
            Self::FirstOverride | Self::ConflictingOverride => "overrides",
            Self::Key(name)
            | Self::Value(name)
            | Self::ImportPath(name)
            | Self::ImportAlias(name)
            | Self::DefaultImportAlias(name) => name,
        }
    }
}

impl fmt::Display for ManifestFieldLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax => f.write_str("here"),
            Self::Key(name) => write!(f, "`{name}` declared here"),
            Self::Value(name) => write!(f, "value of `{name}`"),
            Self::ImportPath(_) => f.write_str("package referenced here"),
            Self::ImportAlias(name) => write!(f, "declares alias `@{name}`"),
            Self::DefaultImportAlias(name) => write!(f, "defaults to `@{name}`"),
            Self::FirstOverride => f.write_str("first override here"),
            Self::ConflictingOverride => f.write_str("conflicting override here"),
        }
    }
}

impl ManifestFieldError {
    /// Discovery and planning add context before a command receives the error.
    pub fn in_chain(error: &anyhow::Error) -> Option<&Self> {
        error.chain().find_map(|cause| cause.downcast_ref())
    }

    /// Resolve labels only when their original input is available.
    pub fn locations(&self) -> impl Iterator<Item = (&ManifestFieldLabel, Loc)> {
        self.declarations
            .iter()
            .filter_map(|(label, span)| Some((label, self.source_text.as_ref()?.loc(span))))
    }
}

impl fmt::Display for ManifestFieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "[E{:04}] {} in {}.",
            self.error_code,
            self.message,
            self.path.display(),
        )?;
        for (key, loc) in self.locations() {
            write!(
                f,
                "\n  `{}` at {}:{}:{}",
                key.name(),
                self.path.display(),
                loc.start.line,
                loc.start.column,
            )?;
        }
        Ok(())
    }
}
