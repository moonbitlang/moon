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

use std::ffi::OsString;
use std::path::PathBuf;

use anyhow::{Context, bail};
use moonutil::toolchain;

use super::{UniversalFlags, process::ProcessAction};
use crate::run::{ExecutionMode, command_for};

/// Create a new MoonBit module
///
/// The SDK's project generator handles all arguments after `new`.
/// Run `moon new --help` to see the options supported by your SDK.
#[derive(Debug, clap::Parser)]
pub(super) struct NewSubcommand {
    /// Arguments forwarded to the project generator
    #[arg(value_hint = clap::ValueHint::Other)]
    pub args: Vec<OsString>,
}

pub(super) fn generator_path() -> PathBuf {
    toolchain::bin().join("moon_new.wasm")
}

pub(super) fn run_new(cli: &UniversalFlags, cmd: NewSubcommand) -> anyhow::Result<ProcessAction> {
    if cli.dry_run {
        bail!("dry-run is not supported for new")
    }
    let generator = generator_path();
    if !generator
        .try_exists()
        .with_context(|| format!("failed to locate {}", generator.display()))?
    {
        bail!(
            "Project generator missing at {}. Update your MoonBit SDK to use `moon new`.",
            generator.display()
        );
    }
    let mut command = command_for(ExecutionMode::MoonRun, &generator);
    command.args(cmd.args);
    Ok(ProcessAction::Delegate(command))
}
