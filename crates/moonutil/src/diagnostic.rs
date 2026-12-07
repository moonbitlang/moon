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

use crate::moon_pkg::{Loc, Span};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// Manifest inputs retained for a terminal renderer. Clones share the same command's inputs.
#[derive(Clone, Debug, Default)]
pub struct ManifestSources(Arc<Mutex<HashMap<PathBuf, Arc<String>>>>);

impl ManifestSources {
    pub fn get(&self, path: &Path) -> Option<Arc<String>> {
        self.0.lock().unwrap().get(path).cloned()
    }

    /// Parallel discovery may reach one file through several module identities.
    /// Every parser in this invocation uses the same winning buffer for that path.
    pub fn read(&self, path: &Path) -> std::io::Result<Arc<String>> {
        if let Some(text) = self.get(path) {
            return Ok(text);
        }
        let text = Arc::new(std::fs::read_to_string(path)?);
        let mut files = self.0.lock().unwrap();
        Ok(Arc::clone(files.entry(path.into()).or_insert(text)))
    }

    pub fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
}

pub const DEPRECATED_SYNTAX: u32 = 27;
pub const UNUSED_PACKAGE: u32 = 29;
/// `invalid_moon_pkg_config` in the compiler's diagnostic catalog.
pub const INVALID_MOON_PKG_CONFIG: u32 = 4192;

#[derive(Debug)]
pub struct ManifestWarning {
    pub code: u32,
    pub path: PathBuf,
    /// Legacy JSON manifests have no token locations.
    pub span: Option<Span>,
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

/// Route source inputs and warnings independently (for example, silence warnings during check's format pass).
pub struct WithManifestSources<'a> {
    pub sources: Option<&'a ManifestSources>,
    pub reporter: &'a dyn DiagnosticReporter,
}

impl DiagnosticReporter for WithManifestSources<'_> {
    fn sources(&self) -> Option<&ManifestSources> {
        self.sources
    }

    fn report(&self, warning: ManifestWarning) -> anyhow::Result<()> {
        self.reporter.report(warning)
    }
}

pub trait DiagnosticReporter: Sync {
    fn sources(&self) -> Option<&ManifestSources> {
        None
    }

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
