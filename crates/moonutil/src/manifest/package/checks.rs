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

//! Package-specific checks on the original DSL declarations, before lowering.

use std::{collections::HashMap, path::Path};

use crate::{
    diagnostic::INVALID_MOON_PKG_CONFIG,
    manifest::ManifestFieldError,
    moon_pkg::{Declaration, Located},
};

/// Each of these declarations contributes an element to an array during normalization.
pub(super) fn is_repeatable_setting(name: &str) -> bool {
    matches!(name, "dev_build" | "rule")
}

pub(super) fn check_declarations(
    declarations: &[Located<Declaration>],
    source: &str,
    path: &Path,
) -> Result<(), ManifestFieldError> {
    let mut seen = HashMap::new();
    for declaration in declarations {
        let key = match &declaration.inner {
            Declaration::Assign { key, .. } | Declaration::Call { key, .. } => key,
            // Import blocks may repeat, including with different target conditions.
            Declaration::Import { .. } => continue,
        };
        let name = key.inner.as_str();
        let (message, original) = match name {
            name if is_repeatable_setting(name) => continue,
            "options"
            | "warnings"
            | "formatter"
            | "supported_targets"
            | "pkgtype"
            | "experimental"
            | "proof_enabled"
            | "max_concurrent_tests"
            | "regex_backend"
            | "virtual" => {
                let Some(first) = seen.insert(name, key) else {
                    continue;
                };
                (format!("Duplicate key '{name}'"), Some(first))
            }
            _ => (format!("Unexpected key '{name}'"), None),
        };
        return Err(ManifestFieldError {
            error_code: INVALID_MOON_PKG_CONFIG,
            message,
            path: path.to_owned(),
            declarations: std::iter::once(key)
                .chain(original)
                .map(|key| (key.inner.clone(), key.span.clone()))
                .collect(),
            source_text: Some(source.into()),
        });
    }
    Ok(())
}
