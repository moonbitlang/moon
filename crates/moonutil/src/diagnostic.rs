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

//! Located package-manifest warnings emitted during discovery.

use crate::moon_pkg::{Loc, Span};
use std::path::PathBuf;

pub const DEPRECATED_SYNTAX: u32 = 27;
/// `invalid_moon_pkg_config` in the compiler's diagnostic catalog.
pub const INVALID_MOON_PKG_CONFIG: u32 = 4192;

#[derive(Debug)]
pub struct ManifestWarning {
    pub code: u32,
    pub path: PathBuf,
    pub span: Span,
    pub message: String,
    /// Module and package warning options, in precedence order.
    pub warn_list: String,
    pub fix: Option<ManifestFix>,
}

/// All edits in a manifest fix belong to the manifest that issued it.
#[derive(Debug)]
pub struct ManifestFix {
    pub title: String,
    pub edits: Vec<ManifestEdit>,
}

#[derive(Debug)]
pub struct ManifestEdit {
    pub loc: Loc,
    pub expect: String,
    pub new_text: String,
}

pub trait DiagnosticReporter: Sync {
    fn report(&self, diagnostic: ManifestWarning, source: &str) -> anyhow::Result<()>;
}

impl<F> DiagnosticReporter for F
where
    F: Fn(ManifestWarning, &str) -> anyhow::Result<()> + Sync,
{
    fn report(&self, diagnostic: ManifestWarning, source: &str) -> anyhow::Result<()> {
        self(diagnostic, source)
    }
}

pub struct IgnoreDiagnostics;
impl DiagnosticReporter for IgnoreDiagnostics {
    fn report(&self, _: ManifestWarning, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
}

impl DiagnosticReporter for crate::user_log::UserLog {
    fn report(&self, diagnostic: ManifestWarning, _: &str) -> anyhow::Result<()> {
        self.warn(diagnostic.message);
        Ok(())
    }
}
