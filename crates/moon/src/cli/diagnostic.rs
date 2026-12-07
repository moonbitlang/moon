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

//! Command destinations for manifest diagnostics.
use std::io::{self, IsTerminal};

use moonbuild::execution::{JsonBuildDiagnostic, OutputStyle, render_manifest_warning};
use moonbuild_rupes_recta::{pkg_solve::PackageResolutionError, resolve::ProjectResolutionError};
use moonutil::{
    command_output::CommandOutput,
    diagnostic::{
        DEPRECATED_SYNTAX, DiagnosticReporter, INVALID_MOON_PKG_CONFIG, ManifestWarning,
        UNUSED_PACKAGE,
    },
    manifest::{ManifestFieldError, ManifestFieldLabel},
};

use super::BuildFlags;

/// A graph verification failure can carry located diagnostics alongside other errors.
#[derive(Default)]
pub(super) struct ManifestFailures<'a> {
    pub diagnostics: Vec<ManifestFieldError>,
    pub other_errors: Vec<&'a PackageResolutionError>,
}

pub(super) fn manifest_failures(error: &anyhow::Error) -> Option<ManifestFailures<'_>> {
    if let Some(field) = ManifestFieldError::in_chain(error) {
        return Some(ManifestFailures {
            diagnostics: vec![field.clone()],
            other_errors: Vec::new(),
        });
    }
    let ProjectResolutionError::PackageResolutionError(resolution) = error
        .chain()
        .find_map(|cause| cause.downcast_ref::<ProjectResolutionError>())?
    else {
        return None;
    };
    let errors = match resolution.as_ref() {
        PackageResolutionError::Multiple(group) => group.0.as_slice(),
        single => std::slice::from_ref(single),
    };
    let mut failures = ManifestFailures::default();
    for err in errors {
        if let Some(diagnostic) = package_manifest_diagnostic(err) {
            failures.diagnostics.push(diagnostic);
        } else {
            failures.other_errors.push(err);
        }
    }
    (!failures.diagnostics.is_empty()).then_some(failures)
}

fn package_manifest_diagnostic(error: &PackageResolutionError) -> Option<ManifestFieldError> {
    let (path, declarations) = match error {
        PackageResolutionError::ImportNotFound {
            import,
            location: Some(location),
            ..
        } => {
            let (path, span) = location.as_ref();
            (
                path,
                vec![(ManifestFieldLabel::ImportPath(import.clone()), span.clone())],
            )
        }
        PackageResolutionError::ConflictingImportAlias {
            alias,
            declarations: Some(bindings),
            ..
        } => {
            let (path, [earlier, later]) = bindings.as_ref();
            let labels = [later, earlier]
                .into_iter()
                .map(|decl| match &decl.alias {
                    Some(span) => (ManifestFieldLabel::ImportAlias(alias.clone()), span.clone()),
                    None => (
                        ManifestFieldLabel::DefaultImportAlias(alias.clone()),
                        decl.path.clone(),
                    ),
                })
                .collect();
            (path, labels)
        }
        _ => return None,
    };
    Some(ManifestFieldError {
        error_code: INVALID_MOON_PKG_CONFIG,
        message: error.to_string(),
        path: path.clone(),
        declarations,
    })
}

#[derive(Debug, thiserror::Error)]
#[error("manifest warning treated as an error")]
pub(super) struct ReportedManifestError;

/// Apply warning switches in compiler order. The compiler validates the full
/// warning list, including mnemonics unrelated to manifest diagnostics.
pub(super) fn warning_level(
    warning: &ManifestWarning,
    flags: Option<&BuildFlags>,
) -> Option<log::Level> {
    let mut level = Some(log::Level::Warn);
    for options in [
        warning.warn_list.as_str(),
        flags.and_then(|f| f.warn_list.as_deref()).unwrap_or(""),
        if flags.is_some_and(|f| f.deny_warn) {
            "@a"
        } else {
            ""
        },
    ] {
        let mut rest = options;
        while !rest.is_empty() {
            let (action, selectors) = match rest.as_bytes()[0] {
                op @ (b'+' | b'-' | b'@') => (op, &rest[1..]),
                _ => (b'+', rest),
            };
            // A number or range can be followed immediately by a mnemonic,
            // which moonc treats as a fresh, implicitly enabled selector.
            let end = if selectors.starts_with(|c: char| c.is_ascii_digit()) {
                selectors.find(|c: char| !c.is_ascii_digit() && c != '.')
            } else {
                selectors.find(['+', '-', '@'])
            }
            .unwrap_or(selectors.len());
            let selector = &selectors[..end];
            rest = &selectors[end..];
            let applies = match selector {
                "a" | "A" | "all" => true,
                "deprecated_syntax" => warning.code == DEPRECATED_SYNTAX,
                "unused_package" => warning.code == UNUSED_PACKAGE,
                _ => {
                    let (start, end) = selector.split_once("..").unwrap_or((selector, selector));
                    start
                        .parse::<u32>()
                        .ok()
                        .zip(end.parse::<u32>().ok())
                        .is_some_and(|(a, b)| (a..=b).contains(&warning.code))
                }
            };
            if applies {
                // moonc's @ promotes an active warning; + preserves a promotion.
                level = match action {
                    b'-' => None,
                    b'@' => level.map(|_| log::Level::Error),
                    _ => level.or(Some(log::Level::Warn)),
                };
            }
        }
    }
    level
}

pub(super) enum CommandDiagnostics<'a> {
    Terminal(&'a CommandOutput),
    Build(&'a CommandOutput, &'a BuildFlags),
}

impl DiagnosticReporter for CommandDiagnostics<'_> {
    fn sources(&self) -> Option<&moonutil::diagnostic::ManifestSources> {
        match self {
            Self::Terminal(output) => Some(&output.manifest_sources),
            Self::Build(output, flags) => {
                (flags.output_style() == OutputStyle::Fancy).then_some(&output.manifest_sources)
            }
        }
    }
    fn report(&self, diagnostic: ManifestWarning) -> anyhow::Result<()> {
        let (log, flags) = match self {
            Self::Terminal(output) => (output.user_log(), None),
            Self::Build(output, flags) => (output.user_log(), Some(*flags)),
        };
        let Some(level) = warning_level(&diagnostic, flags) else {
            return Ok(());
        };
        let denied = level == log::Level::Error;
        match self {
            Self::Build(output, flags) if flags.output_style() == OutputStyle::Json => {
                output.write_result(|writer| -> anyhow::Result<()> {
                    serde_json::to_writer(
                        &mut *writer,
                        &JsonBuildDiagnostic::manifest_warning(
                            &diagnostic,
                            if denied { "error" } else { "warning" },
                        )
                        .value,
                    )?;
                    writeln!(writer)?;
                    Ok(())
                })?;
            }
            Self::Build(_, flags) if flags.output_style() == OutputStyle::Raw => {
                let range = diagnostic
                    .span
                    .as_ref()
                    .map(|span| {
                        let start = span.loc.start;
                        let end = span.loc.end;
                        format!(
                            ":{}:{}-{}:{}",
                            start.line, start.column, end.line, end.column
                        )
                    })
                    .unwrap_or_default();
                let msg = format!(
                    "{}{range} [E{:04}] {}",
                    diagnostic.path.display(),
                    diagnostic.code,
                    diagnostic.message
                );
                if denied {
                    log.error(msg)
                } else {
                    log.warn(msg)
                }
            }
            _ if log.is_enabled(level) => {
                let stderr = io::stderr().lock();
                let source = self
                    .sources()
                    .and_then(|sources| sources.get(&diagnostic.path));
                render_manifest_warning(
                    &diagnostic,
                    source.as_deref().map(String::as_str),
                    denied,
                    stderr.is_terminal(),
                    stderr,
                )?;
            }
            _ => (),
        }
        if denied {
            return Err(ReportedManifestError.into());
        }
        Ok(())
    }
}
