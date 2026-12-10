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
use std::sync::atomic::{AtomicBool, Ordering};

use moonbuild::execution::{JsonBuildDiagnostic, OutputStyle, render_manifest_warning};
use moonbuild_rupes_recta::{
    ResolvedProject, pkg_solve::PackageResolutionError, resolve::PackageResolution,
};
use moonutil::{
    command_output::CommandOutput,
    diagnostic::{
        DEPRECATED_SYNTAX, DiagnosticReporter, INVALID_MOON_PKG_CONFIG, ManifestSources,
        ManifestWarning, UNUSED_PACKAGE,
    },
    manifest::{ManifestFieldError, ManifestFieldLabel},
    user_log::UserLog,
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
    let resolution = error
        .chain()
        .find_map(|cause| cause.downcast_ref::<PackageResolutionError>())?;
    let errors = match resolution {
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
            // TODO: Extend file-only missing-import reporting alongside the
            // single-file discovery error; preserve its existing channel meanwhile.
            let span = location.span.as_ref()?;
            (
                &location.file,
                vec![(ManifestFieldLabel::ImportPath(import.clone()), span.clone())],
            )
        }
        PackageResolutionError::InternalImportForbidden {
            dependency,
            location: Some(location),
            ..
        } => {
            let labels = location
                .span
                .iter()
                .map(|span| {
                    (
                        ManifestFieldLabel::ImportPath(dependency.fqn().to_string()),
                        span.clone(),
                    )
                })
                .collect();
            (&location.file, labels)
        }
        PackageResolutionError::ConflictingImportAlias {
            alias,
            declarations: Some(bindings),
            ..
        } => {
            let [earlier, later] = bindings.as_ref();
            // The current renderer labels one original file. Readers supply
            // every import of a package from that file, including script preludes.
            if earlier.location.file != later.location.file {
                return None;
            }
            let labels = [later, earlier]
                .into_iter()
                .map(|decl| {
                    Some(match &decl.alias {
                        Some(span) => {
                            (ManifestFieldLabel::ImportAlias(alias.clone()), span.clone())
                        }
                        None => (
                            ManifestFieldLabel::DefaultImportAlias(alias.clone()),
                            decl.location.span.as_ref()?.clone(),
                        ),
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            (&later.location.file, labels)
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

#[derive(Clone, Copy)]
pub(super) enum ManifestErrorPolicy {
    StopAfterPhase,
    Continue,
}

/// Delivers diagnostics as they arrive, then applies the caller's stop policy
/// at a phase boundary. A promoted warning is not a failure to deliver it.
pub(super) struct ManifestDiagnostics<'a> {
    flags: Option<&'a BuildFlags>,
    sources: Option<&'a ManifestSources>,
    destination: ManifestDestination<'a>,
    policy: ManifestErrorPolicy,
    denied: AtomicBool,
}

#[derive(Clone, Copy)]
enum ManifestDestination<'a> {
    Render(&'a CommandOutput),
    Collect(&'a (dyn Fn(ManifestWarning, log::Level) -> anyhow::Result<()> + Sync)),
}

impl<'a> ManifestDiagnostics<'a> {
    pub(super) fn rendered(output: &'a CommandOutput, flags: Option<&'a BuildFlags>) -> Self {
        let style = flags.map_or(OutputStyle::Fancy, BuildFlags::output_style);
        Self {
            flags,
            sources: (style == OutputStyle::Fancy).then_some(&output.manifest_sources),
            destination: ManifestDestination::Render(output),
            policy: ManifestErrorPolicy::StopAfterPhase,
            denied: AtomicBool::new(false),
        }
    }

    pub(super) fn collecting(
        flags: Option<&'a BuildFlags>,
        sources: Option<&'a ManifestSources>,
        emit: &'a (dyn Fn(ManifestWarning, log::Level) -> anyhow::Result<()> + Sync),
        policy: ManifestErrorPolicy,
    ) -> Self {
        Self {
            flags,
            sources,
            destination: ManifestDestination::Collect(emit),
            policy,
            denied: AtomicBool::new(false),
        }
    }

    /// Handle one complete resolution attempt. Its warnings are delivered before
    /// selecting the phase error or applying command policy. The attempt's status
    /// stays local, including when diagnostic delivery fails.
    pub(super) fn finish_resolution(
        &self,
        resolution: PackageResolution,
        user_log: &UserLog,
    ) -> anyhow::Result<ResolvedProject> {
        let phase = Self {
            flags: self.flags,
            sources: self.sources,
            destination: self.destination,
            policy: self.policy,
            denied: AtomicBool::new(false),
        };
        phase.finish(moonbuild::prepare::report_package_resolution(
            resolution, user_log, &phase,
        ))
    }

    /// Preserve the phase's own error, including errors discovered alongside
    /// warnings. Consume its policy state even on failure so watch can retry.
    /// The caller must have joined any parallel diagnostic producers first.
    // TODO: Give discovery its own attempt-scoped state when parsed manifest
    // inputs stop belonging to the command's output. Resolution owns its batch.
    pub(super) fn finish<T>(&self, result: anyhow::Result<T>) -> anyhow::Result<T> {
        let denied = self.denied.swap(false, Ordering::Relaxed);
        let value = result?;
        if denied && matches!(self.policy, ManifestErrorPolicy::StopAfterPhase) {
            return Err(ReportedManifestError.into());
        }
        Ok(value)
    }
}

impl DiagnosticReporter for ManifestDiagnostics<'_> {
    fn sources(&self) -> Option<&ManifestSources> {
        self.sources
    }

    fn report(&self, diagnostic: ManifestWarning) -> anyhow::Result<()> {
        let Some(level) = warning_level(&diagnostic, self.flags) else {
            return Ok(());
        };
        if level == log::Level::Error {
            self.denied.store(true, Ordering::Relaxed);
        }
        match self.destination {
            ManifestDestination::Render(output) => self.render(output, &diagnostic, level),
            ManifestDestination::Collect(emit) => emit(diagnostic, level),
        }
    }
}

/// Apply warning switches in compiler order. The compiler validates the full
/// warning list, including mnemonics unrelated to manifest diagnostics.
fn warning_level(warning: &ManifestWarning, flags: Option<&BuildFlags>) -> Option<log::Level> {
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

impl ManifestDiagnostics<'_> {
    fn render(
        &self,
        output: &CommandOutput,
        diagnostic: &ManifestWarning,
        level: log::Level,
    ) -> anyhow::Result<()> {
        let log = output.user_log();
        let denied = level == log::Level::Error;
        match self
            .flags
            .map_or(OutputStyle::Fancy, BuildFlags::output_style)
        {
            OutputStyle::Json => {
                output.write_result(|writer| -> anyhow::Result<()> {
                    serde_json::to_writer(
                        &mut *writer,
                        &JsonBuildDiagnostic::manifest_warning(
                            diagnostic,
                            if denied { "error" } else { "warning" },
                        )
                        .value,
                    )?;
                    writeln!(writer)?;
                    Ok(())
                })?;
            }
            OutputStyle::Raw => {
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
                    diagnostic,
                    source.as_deref().map(String::as_str),
                    denied,
                    stderr.is_terminal(),
                    stderr,
                )?;
            }
            _ => (),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn warning() -> ManifestWarning {
        ManifestWarning {
            code: DEPRECATED_SYNTAX,
            path: "moon.pkg".into(),
            span: None,
            message: "deprecated declaration".into(),
            warn_list: String::new(),
            fix: None,
        }
    }

    #[test]
    fn continuation_policy_does_not_depend_on_source_retention() {
        let flags = BuildFlags {
            deny_warn: true,
            ..Default::default()
        };
        let sources = ManifestSources::default();
        for sources in [None, Some(&sources)] {
            for policy in [
                ManifestErrorPolicy::StopAfterPhase,
                ManifestErrorPolicy::Continue,
            ] {
                let delivered = std::sync::Mutex::new(Vec::new());
                let emit = |_: ManifestWarning, level| {
                    delivered.lock().unwrap().push(level);
                    Ok(())
                };
                let diagnostics =
                    ManifestDiagnostics::collecting(Some(&flags), sources, &emit, policy);
                diagnostics.report(warning()).unwrap();
                diagnostics.report(warning()).unwrap();
                assert_eq!(*delivered.lock().unwrap(), [log::Level::Error; 2]);
                let result = diagnostics.finish(Ok(()));
                match policy {
                    ManifestErrorPolicy::StopAfterPhase => {
                        assert!(result.unwrap_err().is::<ReportedManifestError>())
                    }
                    ManifestErrorPolicy::Continue => result.unwrap(),
                }
                // A subsequent watch attempt must not inherit the failure.
                diagnostics.finish(Ok(())).unwrap();
            }
        }
    }

    #[test]
    fn phase_errors_survive_warning_promotion_and_reset_for_retry() {
        let flags = BuildFlags {
            deny_warn: true,
            ..Default::default()
        };
        let diagnostics = ManifestDiagnostics::collecting(
            Some(&flags),
            None,
            &|_, _| Ok(()),
            ManifestErrorPolicy::StopAfterPhase,
        );
        diagnostics.report(warning()).unwrap();
        let error = diagnostics
            .finish::<()>(Err(anyhow::anyhow!("invalid imports")))
            .unwrap_err();
        assert_eq!(error.to_string(), "invalid imports");
        diagnostics.finish(Ok(())).unwrap();
    }

    #[test]
    fn delivery_failure_is_immediate_even_when_collecting_fixes() {
        let flags = BuildFlags {
            deny_warn: true,
            ..Default::default()
        };
        let emit = |_, _| Err(io::Error::from(io::ErrorKind::BrokenPipe).into());
        let diagnostics = ManifestDiagnostics::collecting(
            Some(&flags),
            None,
            &emit,
            ManifestErrorPolicy::Continue,
        );
        let result = diagnostics.report(warning());
        assert_eq!(
            result
                .as_ref()
                .unwrap_err()
                .downcast_ref::<io::Error>()
                .unwrap()
                .kind(),
            io::ErrorKind::BrokenPipe
        );
        let error = diagnostics.finish(result).unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::BrokenPipe
        );
    }
}
