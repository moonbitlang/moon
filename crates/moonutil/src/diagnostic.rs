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
use std::{path::PathBuf, sync::Arc};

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
