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

use std::{
    ffi::OsString,
    io::{IsTerminal, Write},
    process::Command,
};

use anyhow::Context;
use clap::CommandFactory;
use moonbuild::execution::{JsonBuildDiagnostic, OutputStyle, render_manifest_field_error};
use moonutil::{
    command_output::CommandOutput,
    user_log::{UserLogCapture, user_log_level},
};
use tracing_subscriber::{Layer, layer::SubscriberExt};

use super::{
    MoonBuildCli, MoonBuildSubcommands,
    invocation::{
        self, ArtifactHandoffCommand, ArtifactHandoffInvocation, DelegatedInvocation, JsonCommand,
        JsonCommandOutcome, MoonCommand, MoonInvocation, SelectedInvocation,
    },
    process::{self, ProcessAction},
};

const INTERNAL_ERROR_EXIT_CODE: i32 = -1;

pub(super) fn http_runtime() -> anyhow::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .context("failed to start HTTP runtime")
}

/// Drive a single HTTP operation at the synchronous command boundary. Drop
/// the runtime before handing off to builds or other runtime-owning commands.
pub(super) fn run_http<T>(operation: impl Future<Output = anyhow::Result<T>>) -> anyhow::Result<T> {
    http_runtime()?.block_on(operation)
}

pub(crate) fn execute(raw_args: Vec<OsString>) -> i32 {
    let invocation = invocation::select(raw_args).unwrap_or_else(|error| error.exit());
    match invocation {
        SelectedInvocation::ArtifactHandoff(invocation) => run_artifact_handoff(*invocation),
        SelectedInvocation::Help => write_help(),
        SelectedInvocation::Moon(invocation) => run_moon(*invocation),
        SelectedInvocation::Moonx(invocation) => run_moonx(invocation),
        SelectedInvocation::Delegate(invocation) => run_transparent_delegate(invocation),
    }
}

fn run_artifact_handoff(invocation: ArtifactHandoffInvocation) -> i32 {
    let handoff = match moonutil::run_handoff::RunHandoff::open(&invocation.directory) {
        Ok(handoff) => handoff,
        Err(error) => {
            eprintln!("Error: failed to open Moonrun handoff: {error:#}");
            return INTERNAL_ERROR_EXIT_CODE;
        }
    };
    match invocation.command {
        ArtifactHandoffCommand::Run(flags, mut command) => {
            command.handoff = Some(handoff);
            run_moon(MoonInvocation {
                flags,
                command: MoonCommand::Human(Box::new(MoonBuildSubcommands::Run(*command))),
            })
        }
        ArtifactHandoffCommand::Moonx(mut invocation) => {
            invocation.handoff = Some(handoff);
            run_moonx(invocation)
        }
    }
}

fn write_help() -> i32 {
    let mut stderr = std::io::stderr().lock();
    let _ = MoonBuildCli::command().write_long_help(&mut stderr);
    let _ = writeln!(stderr);
    2
}

fn run_transparent_delegate(invocation: DelegatedInvocation) -> i32 {
    let result = prepare_delegate(invocation).and_then(|command| {
        process::execute(ProcessAction::Delegate(command))
            .context("failed to delegate to external command")
    });
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Error: {error:?}");
            INTERNAL_ERROR_EXIT_CODE
        }
    }
}

fn prepare_delegate(invocation: DelegatedInvocation) -> anyhow::Result<Command> {
    match invocation {
        DelegatedInvocation::ToolExec(command) => super::tool::exec::prepare(command),
        DelegatedInvocation::External { current_dir, args } => {
            super::external::prepare_external(args, current_dir.as_deref())
        }
        DelegatedInvocation::IdeHelp { current_dir, args } => super::external::prepare_external(
            std::iter::once(OsString::from("ide")).chain(args),
            current_dir.as_deref(),
        )
        .context("Unable to get help from `ide` utility"),
        DelegatedInvocation::Cram { current_dir, args } => {
            super::cram::prepare_moon_cram(current_dir.as_deref(), args)
        }
        DelegatedInvocation::TestCli { current_dir, args } => {
            super::testcli::prepare(current_dir.as_deref(), args)
        }
        DelegatedInvocation::Login { current_dir } => {
            super::mooncake_adapter::prepare_direct(current_dir.as_deref(), &["login"])
        }
        DelegatedInvocation::Register { current_dir } => {
            super::mooncake_adapter::prepare_direct(current_dir.as_deref(), &["register"])
        }
    }
}

fn run_moonx(invocation: super::moonx::MoonxInvocation) -> i32 {
    // moonx intentionally has no Moon tracing or workspace bootstrap. It owns
    // standalone or registry preparation, then returns the final program as a
    // process action.
    let verbose = invocation.verbose;
    let output = CommandOutput::new(user_log_level(verbose, !verbose));
    let result = super::moonx::prepare(invocation, &output).and_then(process::execute);
    match report_manifest_failure(result, OutputStyle::Fancy, &output, 1) {
        Ok(code) => code,
        Err(error) => {
            output.user_log().error(format!("{error:?}"));
            INTERNAL_ERROR_EXIT_CODE
        }
    }
}

fn run_moon(mut invocation: MoonInvocation) -> i32 {
    let (command, json) = match invocation.command {
        MoonCommand::Human(command) => (Some(command), None),
        MoonCommand::Json(json) => (None, Some(json)),
    };
    let (output, capture) = if json.is_some() {
        let (output, capture) = CommandOutput::captured(invocation.flags.user_log_level());
        (output, Some(capture))
    } else {
        (CommandOutput::new(invocation.flags.user_log_level()), None)
    };

    if let Some(dir) = &invocation.flags.source_tgt_dir.cwd
        && let Err(error) = std::env::set_current_dir(dir)
    {
        let message = format!("failed to change directory to {}: {}", dir.display(), error);
        return finish_bootstrap_error(&output, capture.as_ref(), json.as_deref(), message);
    }

    let trace_guard = init_tracing(invocation.flags.trace, json.is_some());
    let (workspace_env, workspace_env_deprecation_warning) =
        match moonutil::project::current_workspace_env() {
            Ok(result) => result,
            Err(error) => {
                let message = if json.is_some() {
                    format!("{error:#}")
                } else {
                    format!("{error:?}")
                };
                drop(trace_guard);
                return finish_bootstrap_error(&output, capture.as_ref(), json.as_deref(), message);
            }
        };
    invocation.flags.workspace_env = workspace_env;

    if let Some(warning) = workspace_env_deprecation_warning {
        output.user_log().warn(warning);
    }

    if let Some(json) = json {
        let capture = capture
            .as_ref()
            .expect("JSON output should have a captured UserLog");
        let outcome = json.run(&invocation.flags, &output);
        drop(trace_guard);
        return finish_json(&output, capture, outcome);
    }

    let command = *command.expect("human output should retain its parsed command");
    let style = match &command {
        MoonBuildSubcommands::Build(cmd) => cmd.build_flags.output_style(),
        MoonBuildSubcommands::Check(cmd) => cmd.build_flags.output_style(),
        MoonBuildSubcommands::Test(cmd) => cmd.build_flags.output_style(),
        MoonBuildSubcommands::Bench(cmd) => cmd.build_flags.output_style(),
        MoonBuildSubcommands::Run(cmd) => cmd.build_flags.output_style(),
        MoonBuildSubcommands::Bundle(cmd) => cmd.execution.to_build_flags().output_style(),
        MoonBuildSubcommands::Prove(cmd) => cmd.execution.to_build_flags().output_style(),
        _ => OutputStyle::Fancy,
    };
    let result = dispatch(invocation.flags, command, &output);
    drop(trace_guard);
    match report_manifest_failure(result.and_then(process::execute), style, &output, 1) {
        Ok(code) => code,
        Err(error) => {
            output.user_log().error(format!("{error:?}"));
            INTERNAL_ERROR_EXIT_CODE
        }
    }
}

/// A manifest field error already explains why this command (or watch iteration) failed.
pub(super) fn report_manifest_failure<T>(
    result: anyhow::Result<T>,
    style: OutputStyle,
    output: &CommandOutput,
    failure: T,
) -> anyhow::Result<T> {
    result.or_else(|error| {
        if error
            .chain()
            .any(|cause| cause.is::<super::diagnostic::ReportedManifestError>())
        {
            return Ok(failure);
        }
        let Some(failures) = super::diagnostic::manifest_failures(&error) else {
            return Err(error);
        };
        for error in failures.other_errors {
            output.user_log().error(error.to_string());
        }
        for field in failures.diagnostics {
            match style {
                OutputStyle::Fancy => {
                    let stderr = std::io::stderr().lock();
                    render_manifest_field_error(&field, stderr.is_terminal(), stderr)?;
                }
                OutputStyle::Raw => output.user_log().error(field.to_string()),
                OutputStyle::Json => output.write_result(|writer| -> anyhow::Result<()> {
                    serde_json::to_writer(&mut *writer, &JsonBuildDiagnostic::from(&field).value)?;
                    writeln!(writer)?;
                    Ok(())
                })?,
            }
        }
        Ok(failure)
    })
}

fn finish_bootstrap_error(
    output: &CommandOutput,
    capture: Option<&UserLogCapture>,
    json: Option<&dyn JsonCommand>,
    message: String,
) -> i32 {
    match (capture, json) {
        (Some(capture), Some(json)) => finish_json(output, capture, json.bootstrap_error(message)),
        _ => {
            output.user_log().error(message);
            INTERNAL_ERROR_EXIT_CODE
        }
    }
}

fn finish_json(
    output: &CommandOutput,
    capture: &UserLogCapture,
    outcome: JsonCommandOutcome,
) -> i32 {
    let exit_code = outcome.exit_code();
    let result = outcome.finish(output, capture);
    if result.is_err() {
        INTERNAL_ERROR_EXIT_CODE
    } else {
        exit_code
    }
}

fn dispatch(
    flags: crate::cli::UniversalFlags,
    command: MoonBuildSubcommands,
    output: &CommandOutput,
) -> anyhow::Result<ProcessAction> {
    use MoonBuildSubcommands::*;

    match command {
        Add(command) => super::deps::add_cli(flags, command, output.user_log()).map(Into::into),
        Bench(command) => super::bench::run_bench(flags, command, output).map(Into::into),
        Build(command) => super::build::run_build(&flags, command, output).map(Into::into),
        Bundle(command) => super::bundle::run_bundle(flags, command, output).map(Into::into),
        Check(command) => super::check::run_check(&flags, &command, output).map(Into::into),
        Fix(command) => super::fix::run_fix(&flags, &command, output).map(Into::into),
        Prove(command) => super::prove::run_prove(&flags, &command, output).map(Into::into),
        Clean(command) => {
            super::clean::run_clean(&flags, &command, output.user_log()).map(Into::into)
        }
        Cram(command) => super::cram::run_cram(&flags, command, output),
        Coverage(command) => super::coverage::run_coverage(flags, command, output),
        Doc(command) => super::doc::run_doc(flags, command, output).map(Into::into),
        Fetch(command) => {
            super::fetch::fetch_cli(flags, command, output.user_log()).map(Into::into)
        }
        RunPostadd(command) => super::deps::run_postadd_cli(flags, command, output).map(Into::into),
        Work(command) => super::work::work_cli(flags, command, output.user_log()).map(Into::into),
        Fmt(command) => super::fmt::run_fmt(&flags, command, output).map(Into::into),
        GenerateBuildMatrix(command) => {
            super::build_matrix::generate_build_matrix(&flags, command).map(Into::into)
        }
        GenerateTestDriver(command) => {
            super::generate_test_driver::generate_test_driver(flags, command).map(Into::into)
        }
        Info(command) => super::info::run_info(flags, command, output).map(Into::into),
        Explain(command) => super::explain::run_explain(&flags, command).map(Into::into),
        Install(command) => super::deps::install_cli(flags, command, output).map(Into::into),
        Whoami(command) => super::whoami::run_whoami(&flags, command).map(Into::into),
        New(command) => super::new::run_new(&flags, command),
        Publish(command) => {
            super::mooncake_adapter::publish_cli(flags, command, output.user_log()).map(Into::into)
        }
        Package(command) => {
            super::mooncake_adapter::package_cli(flags, command, output.user_log()).map(Into::into)
        }
        Deprecate(command) => {
            super::mooncake_adapter::deprecate_cli(flags, command, output).map(Into::into)
        }
        Remove(command) => {
            super::deps::remove_cli(flags, command, output.user_log()).map(Into::into)
        }
        Run(command) => super::run::run_run(&flags, command, output).map(Into::into),
        Search(command) => super::search::run_search(command, output).map(Into::into),
        View(command) => super::view::run_view(command, output).map(Into::into),
        Test(command) => super::test::run_test(flags, command, output).map(Into::into),
        Tree(command) => super::tree::tree_cli(flags, command, output).map(Into::into),
        Update(command) => super::update::update_cli(flags, command, output).map(Into::into),
        Upgrade(command) => super::upgrade::run_upgrade(flags, command).map(Into::into),
        ShellCompletion(command) => {
            super::shell_completion::gen_shellcomp(&flags, command).map(Into::into)
        }
        Version(command) => super::version::run_version(&flags, command).map(Into::into),
        Tool(command) => super::tool::run_tool(&flags, command).map(Into::into),
        Login(_) | Register(_) | External(_) | TestCli => {
            unreachable!("transparent delegates are selected before Moon runtime setup")
        }
    }
}

/// Initialize logging and tracing-related functionality.
fn init_tracing(
    trace_flag: bool,
    suppress_terminal_output: bool,
) -> Option<tracing_chrome::FlushGuard> {
    let log_env_set = std::env::var("RUST_LOG").is_ok();
    let moon_tracing_env = std::env::var("MOON_TRACE").ok();
    let filter = if suppress_terminal_output {
        tracing_subscriber::EnvFilter::new("off")
    } else {
        tracing_subscriber::EnvFilter::builder()
            .with_default_directive(tracing::Level::WARN.into())
            .from_env_lossy()
    };

    let fmt = tracing_subscriber::fmt::layer()
        .with_ansi(std::io::stderr().is_terminal())
        .with_line_number(log_env_set)
        .with_level(true)
        .with_writer(std::io::stderr);
    let fmt = if !log_env_set {
        fmt.with_target(false).without_time().boxed()
    } else {
        fmt.compact().boxed()
    };

    let chrome_trace = if trace_flag {
        let chrome_filter = tracing_subscriber::EnvFilter::builder()
            .with_default_directive(tracing::Level::TRACE.into())
            .parse_lossy("");
        let (layer, guard) = tracing_chrome::ChromeLayerBuilder::new()
            .include_args(true)
            .file("trace.json")
            .build();
        Some((chrome_filter.and_then(layer), guard))
    } else if let Some(env) = moon_tracing_env.as_deref() {
        let chrome_filter = tracing_subscriber::EnvFilter::builder()
            .with_default_directive(tracing::Level::TRACE.into())
            .parse_lossy(env);
        let (layer, guard) = tracing_chrome::ChromeLayerBuilder::new()
            .include_args(true)
            .build();
        Some((chrome_filter.and_then(layer), guard))
    } else {
        None
    };

    let (chrome_layer, chrome_guard) = chrome_trace.unzip();
    let registry = tracing_subscriber::registry()
        .with(fmt.with_filter(filter))
        .with(chrome_layer);
    tracing::subscriber::set_global_default(registry)
        .expect("Failed to set global tracing subscriber");

    chrome_guard
}
