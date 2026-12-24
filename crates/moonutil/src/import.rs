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

//! Shared import declarations for package manifests and `.mbtx` scripts.

use std::sync::Arc;

use indexmap::IndexSet;
use serde::{Deserialize, Serialize};

use crate::{
    source::{SourceLocation, Span},
    target::TargetBackend,
};

/// Source ranges of one written import, all in the same original file.
/// Shared by all build targets that inherit this declaration.
#[derive(Debug, Clone)]
pub struct ImportSource {
    pub location: SourceLocation,
    pub alias: Option<Span>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(transparent)]
pub struct ImportPath {
    pub text: String,
    /// Source identity survives normalization of the semantic import path.
    #[serde(skip)]
    pub source: Option<Arc<ImportSource>>,
}

impl<T: Into<String>> From<T> for ImportPath {
    fn from(text: T) -> Self {
        Self {
            text: text.into(),
            source: None,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(untagged)]
pub enum Import {
    Simple(ImportPath),
    Alias {
        path: ImportPath,
        alias: Option<String>,
        #[serde(default)]
        sub_package: bool,
        /// Backends selected by an import block's `#cfg`; absent means unconditional.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        targets: Option<IndexSet<TargetBackend>>,
    },
}

impl Import {
    pub fn path(&self) -> &ImportPath {
        match self {
            Self::Simple(path) | Self::Alias { path, .. } => path,
        }
    }

    pub fn get_path(&self) -> &str {
        &self.path().text
    }

    pub fn supports_backend(&self, backend: TargetBackend) -> bool {
        match self {
            Self::Alias {
                targets: Some(targets),
                ..
            } => targets.contains(&backend),
            _ => true,
        }
    }

    pub(crate) fn from_json(path: String, alias: Option<String>) -> anyhow::Result<Self> {
        let Some(alias) = alias.filter(|alias| !alias.is_empty()) else {
            return Ok(Self::Simple(path.into()));
        };
        // The compiler interprets a leading '*' in an interface alias as a wildcard.
        anyhow::ensure!(
            !alias.starts_with('*'),
            "invalid import alias `{alias}` for `{path}`"
        );
        Ok(Self::Alias {
            path: path.into(),
            alias: Some(alias),
            sub_package: false,
            targets: None,
        })
    }
}
