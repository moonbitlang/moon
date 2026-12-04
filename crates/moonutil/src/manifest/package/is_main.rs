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

//! Validate `is-main` against `pkgtype` and resolve whether the package is executable.

use std::path::Path;

use super::migration::{Fix, Migration};
use crate::{
    manifest::{ManifestFieldError, ManifestFieldLabel::Key},
    moon_pkg::Span,
    package::PackageKind,
};

pub(super) fn resolve<'a>(
    kind: Option<PackageKind>,
    is_main: Option<bool>,
    field_keys: impl Iterator<Item = (&'a str, &'a Span)>,
    path: &Path,
) -> anyhow::Result<(bool, Option<Migration>)> {
    let executable = kind.map_or(is_main.unwrap_or(false), |kind| {
        kind == PackageKind::Executable
    });
    let Some(flag) = is_main else {
        return Ok((executable, None));
    };
    let remove = Fix::Remove("Remove redundant `is-main`");
    let (message, fix) = match kind {
        Some(kind) if flag != executable => {
            return Err(ManifestFieldError {
                error_code: crate::diagnostic::INVALID_MOON_PKG_CONFIG,
                source_text: None,
                message: format!(
                    "`pkgtype(kind: \"{}\")` conflicts with `is-main: {flag}`",
                    kind.as_str()
                ),
                path: path.to_owned(),
                declarations: field_keys
                    .filter(|(key, _)| matches!(*key, "pkgtype" | "is-main" | "is_main"))
                    .map(|(key, span)| (Key(key.to_owned()), span.clone()))
                    .collect(),
            }
            .into());
        }
        Some(kind) => (
            format!(
                "`is-main` is redundant with `pkgtype(kind: \"{}\")` in `moon.pkg`. `is-main` is deprecated; please remove it.",
                kind.as_str()
            ),
            remove,
        ),
        None if flag => (
            "`is-main: true` is deprecated; use `pkgtype(kind: \"executable\")` instead.".into(),
            Fix::DeclareKind {
                kind: PackageKind::Executable,
                title: "Declare an executable and remove `is-main`",
            },
        ),
        None => ("`is-main: false` is deprecated; remove it.".into(), remove),
    };
    Ok((
        executable,
        Some(Migration {
            keys: &["is-main", "is_main"],
            message,
            fix: Some(fix),
        }),
    ))
}
