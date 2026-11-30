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

use std::io::{self, IsTerminal, Write};

use anstyle::AnsiColor;

use moonutil::{
    command_output::CommandOutput,
    diagnostic::{Diagnostic, DiagnosticReporter, OutputStyle},
    user_log::UserLog,
};

/// Destination for source diagnostics produced during package discovery.
pub(super) enum CommandDiagnostics<'a> {
    Terminal(&'a UserLog),
    Raw(&'a UserLog),
    Json(&'a CommandOutput),
}

impl<'a> CommandDiagnostics<'a> {
    pub(super) fn for_build(output: &'a CommandOutput, style: OutputStyle) -> Self {
        match style {
            OutputStyle::Fancy => Self::Terminal(output.user_log()),
            OutputStyle::Raw => Self::Raw(output.user_log()),
            OutputStyle::Json => Self::Json(output),
        }
    }
}

impl DiagnosticReporter for CommandDiagnostics<'_> {
    fn report(&self, diagnostic: Diagnostic, source: &str) -> anyhow::Result<()> {
        match self {
            Self::Terminal(log) if log.is_enabled(log::Level::Warn) => {
                let mut stderr = io::stderr().lock();
                diagnostic.render_manifest_warning(source, stderr.is_terminal(), &mut stderr)?;
            }
            Self::Raw(log) if log.is_enabled(log::Level::Warn) => {
                let style = AnsiColor::Yellow.on_default().bold();
                writeln!(
                    anstream::stderr().lock(),
                    "{style}Warning{style:#}: {}:{} [E{:04}] {}",
                    diagnostic.path,
                    diagnostic.loc,
                    diagnostic.error_code,
                    diagnostic.message
                )?;
            }
            Self::Terminal(_) | Self::Raw(_) => {}
            Self::Json(output) => output.write_result(|writer| -> anyhow::Result<()> {
                serde_json::to_writer(&mut *writer, &diagnostic)?;
                writeln!(writer)?;
                Ok(())
            })?,
        }
        Ok(())
    }
}
