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

//! Package-kind diagnostics and fixes for legacy uses of `link`.

use std::path::Path;

use super::migration::{Fix, Migration};
use crate::{
    manifest::ManifestFieldError,
    moon_pkg::FieldLocation,
    package::{BoolOrLink, PackageKind},
};

pub(super) fn resolve(
    kind: Option<PackageKind>,
    is_main: bool,
    link: Option<&BoolOrLink>,
    fields: &[FieldLocation],
    path: &Path,
) -> anyhow::Result<(bool, Option<Migration>)> {
    let force_link = match kind {
        Some(PackageKind::ForeignLibrary) => true,
        Some(PackageKind::Library | PackageKind::Executable) => false,
        None => matches!(link, Some(BoolOrLink::Bool(true))),
    };
    let remove = Some(Fix::Remove("Remove redundant boolean `link`"));
    let (message, fix) = match (kind, link) {
        (Some(kind), Some(BoolOrLink::Bool(flag))) => {
            // An explicitly declared executable links regardless of the legacy boolean.
            if kind != PackageKind::Executable && *flag != force_link {
                return Err(ManifestFieldError::pkgtype_conflict(
                    kind, "link", *flag, fields, path,
                )
                .into());
            }
            (
                format!(
                    "Remove the deprecated `link: {flag}` setting. The package kind is already declared as `{}`.",
                    kind.as_str()
                ),
                remove,
            )
        }
        (None, Some(BoolOrLink::Bool(false))) => {
            ("`link: false` is deprecated; remove it.".into(), remove)
        }
        (None, Some(BoolOrLink::Bool(true))) if is_main => (
            "`link: true` is deprecated; remove it from executable packages.".into(),
            remove,
        ),
        (None, Some(BoolOrLink::Bool(true))) => (
            "`link: true` is deprecated; use `pkgtype(kind: \"foreign_library\")` instead.".into(),
            Some(Fix::DeclareKind {
                kind: PackageKind::ForeignLibrary,
                title: "Declare a foreign library and remove boolean `link`",
            }),
        ),
        (None, Some(BoolOrLink::Link(_))) => (
            format!(
                "Package manifest `{}` configures `link` without declaring `pkgtype`. Declare the intended package kind explicitly.",
                path.display()
            ),
            None,
        ),
        _ => return Ok((force_link, None)),
    };
    Ok((
        force_link,
        Some(Migration {
            keys: &["link"],
            message,
            fix,
        }),
    ))
}
