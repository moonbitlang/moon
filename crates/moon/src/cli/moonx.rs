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

use std::{ffi::OsString, path::Path, path::PathBuf};

use anyhow::Context;
use clap::Parser;
use mooncake::registry::RegistryClient;
use moonutil::cli_support::MoonxCli;
use moonutil::command_output::CommandOutput;

use super::registry_runner;

#[derive(Debug)]
pub(super) struct MoonxInvocation {
    pub(super) handoff: Option<moonutil::run_handoff::RunHandoff>,
    pub(super) experimental_policy: Option<PathBuf>,
    daemon: bool,
    pub(super) verbose: bool,
    input: String,
    args: Vec<String>,
}

pub(super) fn is_moonx_invocation(raw_args: &[OsString]) -> bool {
    raw_args
        .first()
        .is_some_and(|arg| moonutil::constants::is_moonx_executable(arg))
}

pub(super) fn parse_from(raw_args: &[OsString]) -> Result<MoonxInvocation, clap::Error> {
    let cli = MoonxCli::try_parse_from(raw_args)?;
    let (input, args) = cli.input_and_args();
    let input = input.to_owned();
    let args = args.to_vec();
    Ok(MoonxInvocation {
        handoff: None,
        experimental_policy: cli.experimental_policy,
        daemon: cli.daemon,
        verbose: cli.verbose,
        input,
        args,
    })
}

pub(super) fn prepare(
    invocation: MoonxInvocation,
    output: &CommandOutput,
) -> anyhow::Result<super::process::ProcessAction> {
    let user_log = output.user_log();
    let MoonxInvocation {
        handoff,
        experimental_policy,
        daemon,
        verbose,
        input,
        args,
    } = invocation;

    let policy_relay = moonutil::policy_transport::PolicyTransfer::take_from_env()?
        .map(moonutil::policy_transport::PolicyTransfer::into_relay);
    // Retain the standalone build lock through handoff publication. Ordinary
    // execution starts after this function returns and drops the build result.
    let standalone = if is_mbtx_input(&input) {
        let dirs = moonutil::project::SourceTargetDirs {
            cwd: None,
            target_dir: None,
        }
        .single_file_package_dirs(&input)?;
        Some(moonbuild::compile::build_standalone_wasm(
            dirs,
            false,
            verbose,
            Some(&output.manifest_sources),
            user_log,
        )?)
    } else {
        None
    };
    let wasm_path = match &standalone {
        Some(built) => built.executable.clone(),
        None => {
            let registry = RegistryClient::configured(user_log);
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_io()
                .enable_time()
                .build()
                .context("failed to start Wasm download runtime")?;
            runtime.block_on(registry.acquire_executable_wasm(&input, user_log))?
        }
    };
    let policy = experimental_policy.as_deref().or_else(|| {
        standalone
            .as_ref()
            .and_then(|built| built.policy_source.as_deref())
    });
    let policy_source_dir = None;

    if let Some(handoff) = handoff {
        // The supervisor parses the same frontend and owns execution settings,
        // including --daemon. This helper only prepares and delivers the Wasm.
        handoff.publish(&wasm_path, &args, policy, policy_source_dir)?;
        return Ok(super::process::ProcessAction::Exit(0));
    }

    registry_runner::prepare_artifact(
        &wasm_path,
        policy,
        policy_source_dir,
        policy_relay,
        daemon,
        &args,
        user_log,
    )
}

fn is_mbtx_input(input: &str) -> bool {
    Path::new(input)
        .extension()
        .is_some_and(|extension| extension == "mbtx")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invoked_as(name: &str) -> bool {
        is_moonx_invocation(&[OsString::from(name)])
    }

    #[test]
    fn recognizes_moonx_executable_names() {
        assert!(invoked_as("moonx"));
        assert!(invoked_as("moonx.exe"));
    }

    #[test]
    fn executable_name_case_matches_platform_rules() {
        assert_eq!(invoked_as("MOONX"), cfg!(windows));
        assert_eq!(invoked_as("Moonx.exe"), cfg!(windows));
    }

    #[test]
    fn rejects_moon_executable_names() {
        assert!(!invoked_as("moon"));
        assert!(!invoked_as("moon.exe"));
    }

    #[test]
    fn recognizes_standalone_mbtx_inputs() {
        assert!(is_mbtx_input("script.mbtx"));
        assert!(is_mbtx_input("path/to/script.mbtx"));
        assert!(!is_mbtx_input("user/module/package"));
        assert!(!is_mbtx_input("script.mbt"));
    }
}
