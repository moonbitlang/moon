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

//! Command parsing, selection, and orchestration. Only `execute` is exposed to
//! the rest of the binary; command definitions and planning adapters stay here.

mod bench;
mod build;
mod build_flags;
mod build_matrix;
mod bundle;
mod check;
mod clean;
mod coverage;
mod cram;
mod deps;
mod diagnostic;
mod doc;
mod explain;
mod external;
mod fetch;
mod fix;
mod fmt;
mod generate_test_driver;
mod generated_mbti;
mod info;
mod install_binary;
mod invocation;
mod mooncake_adapter;
mod moonx;
mod new;
mod process;
mod profile;
mod prove;
#[cfg(test)]
mod registry_output_tests;
mod registry_queries;
mod registry_runner;
mod run;
mod runtime;
mod search;
mod selection;
mod shell_completion;
mod target;
mod test;
mod testcli;
#[cfg(test)]
mod tests;
mod tool;
mod tree;
mod update;
mod upgrade;
mod version;
mod view;
mod whoami;
mod work;
use build_flags::BuildFlags;
pub(crate) use runtime::execute;

use bench::BenchSubcommand;
use build::BuildSubcommand;
use build_matrix::GenerateBuildMatrix;
use bundle::BundleSubcommand;
use check::CheckSubcommand;
use clean::CleanSubcommand;
use coverage::CoverageSubcommand;
use cram::CramSubcommand;
use deps::{InstallSubcommand, RunPostaddSubcommand};
use doc::DocSubcommand;
use explain::ExplainSubcommand;
use fetch::FetchSubcommand;
use fix::FixSubcommand;
use fmt::FmtSubcommand;
use generate_test_driver::GenerateTestDriverSubcommand;
use info::InfoSubcommand;
use mooncake::cli::{
    DeprecateSubcommand, LoginSubcommand, PackageSubcommand, PublishSubcommand, RegisterSubcommand,
};
use mooncake::pkg::{add::AddSubcommand, remove::RemoveSubcommand};
use new::NewSubcommand;
use prove::ProveSubcommand;
use run::RunSubcommand;
use search::SearchSubcommand;
use shell_completion::ShellCompSubCommand;
use test::TestSubcommand;
use tool::ToolSubcommand;
use tree::TreeSubcommand;
use update::UpdateSubcommand;
use upgrade::UpgradeSubcommand;
use version::VersionSubcommand;
use view::ViewSubcommand;
use whoami::WhoamiSubcommand;
use work::WorkSubcommand;

/// Shared JSON output for `moon run/test/bench --build-only`.
#[derive(serde::Serialize, Clone)]
struct TestArtifacts {
    artifacts_path: Vec<std::path::PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    test_filter_args: Vec<String>,
}

fn standalone_mbtx_path<'a>(
    paths: &'a [std::path::PathBuf],
    command: &str,
) -> anyhow::Result<Option<&'a std::path::Path>> {
    let Some(path) = paths.iter().find(|path| {
        path.extension()
            .is_some_and(|extension| extension == "mbtx")
            && path.is_file()
    }) else {
        return Ok(None);
    };

    anyhow::ensure!(
        paths.len() == 1,
        "standalone `.mbtx` `{command}` expects exactly one `PATH`"
    );
    Ok(Some(path))
}

#[derive(Debug, clap::Parser, serde::Serialize, Clone)]
#[clap(next_help_heading = "Common Options")]
struct UniversalFlags {
    #[clap(flatten)]
    source_tgt_dir: moonutil::project::SourceTargetDirs,

    #[clap(skip)]
    #[serde(skip)]
    workspace_env: moonutil::project::WorkspaceEnv,

    /// Reduce log output while keeping command results visible
    #[clap(long, short = 'q', global = true)]
    quiet: bool,

    /// Increase verbosity
    #[clap(long, short = 'v', global = true)]
    verbose: bool,

    /// Trace the execution of the program
    #[clap(long, global = true)]
    trace: bool,

    /// Preview what the command would do, where supported
    #[clap(long, global = true)]
    dry_run: bool,

    /// Enable a comma-separated list of unstable features (must appear before the subcommand)
    #[clap(
        long,
        short = 'Z',
        default_value = "",
        hide_default_value = true,
        env = "MOON_UNSTABLE"
    )]
    unstable_feature: Box<moonutil::features::FeatureGate>,
}

impl UniversalFlags {
    fn user_log_level(&self) -> log::LevelFilter {
        moonutil::user_log::user_log_level(self.verbose, self.quiet)
    }
}

#[derive(Debug, clap::Parser)]
// Keep help formatting independent of other workspace crates enabling
// clap's `wrap_help` feature (for example, the Cucumber test runner).
#[clap(
    name = "moon",
    about = "The build system and package manager for MoonBit.",
    override_usage = "moon [OPTIONS] <COMMAND>",
    term_width = 0
)]
struct MoonBuildCli {
    #[clap(subcommand)]
    pub subcommand: Option<MoonBuildSubcommands>,

    /// Print all version information and exit
    #[clap(short = 'V', long)]
    pub version: bool,

    #[clap(flatten)]
    pub flags: UniversalFlags,
}

#[derive(Debug, clap::Parser)]
enum MoonBuildSubcommands {
    New(NewSubcommand),

    // Build system
    Bundle(BundleSubcommand),
    Build(BuildSubcommand),
    Check(CheckSubcommand),
    Fix(FixSubcommand),
    Prove(ProveSubcommand),
    Run(RunSubcommand),
    Test(TestSubcommand),
    /// Run CLI tests with the current toolchain's mooncram
    ///
    /// Executes `moonrun <toolchain>/bin/mooncram.wasm -- [ARGS]...` without
    /// loading a MoonBit project. All arguments after `testcli`, including
    /// `--help`, `--version`, and `--`, are forwarded unchanged.
    ///
    /// Uses the current toolchain, including MOON_TOOLCHAIN_ROOT and
    /// MOONRUN_OVERRIDE. Moon options such as `-C` must appear before `testcli`;
    /// `--trace` is not supported before this command.
    // Invocation selection retains this opaque tail before Clap runs. The
    // argument declaration supplies help and completion metadata only.
    #[clap(
        name = "testcli",
        arg = clap::Arg::new("args")
            .value_name("ARGS")
            .num_args(0..)
            .help("Arguments forwarded to mooncram")
    )]
    TestCli,
    #[clap(hide = true)]
    Cram(CramSubcommand),
    #[clap(hide = true)]
    GenerateTestDriver(GenerateTestDriverSubcommand),
    Clean(CleanSubcommand),
    Fmt(FmtSubcommand),
    Doc(DocSubcommand),
    Explain(ExplainSubcommand),
    Info(InfoSubcommand),
    Bench(BenchSubcommand),

    // Dependencies
    Add(AddSubcommand),
    Remove(RemoveSubcommand),
    Install(InstallSubcommand),
    Tree(TreeSubcommand),
    Fetch(FetchSubcommand),
    RunPostadd(RunPostaddSubcommand),
    Search(SearchSubcommand),
    View(ViewSubcommand),
    Work(WorkSubcommand),

    // Mooncake
    Login(LoginSubcommand),
    Whoami(WhoamiSubcommand),
    Register(RegisterSubcommand),
    Publish(PublishSubcommand),
    Package(PackageSubcommand),
    Deprecate(DeprecateSubcommand),

    Update(UpdateSubcommand),

    // Misc
    Coverage(CoverageSubcommand),
    GenerateBuildMatrix(GenerateBuildMatrix),
    /// Upgrade toolchains
    Upgrade(UpgradeSubcommand),
    ShellCompletion(ShellCompSubCommand),
    Version(VersionSubcommand),
    #[clap(hide = true)]
    Tool(ToolSubcommand),

    // External subcommands
    #[clap(external_subcommand)]
    External(Vec<String>),
}
#[test]
fn gen_docs_for_moon_help_page() {
    use clap::CommandFactory;

    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let error_codes_dir = std::path::PathBuf::from(&manifest_dir)
        .join("../../crates/moonutil/resources/error_codes/language/error_codes");
    let has_error_code_docs = error_codes_dir
        .read_dir()
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .any(|entry| entry.path().extension().is_some_and(|ext| ext == "md"));
    assert!(
        has_error_code_docs,
        "missing MoonBit docs submodule at {}. Run `git submodule update --init --recursive` before running tests or promoting snapshots.",
        error_codes_dir.display()
    );

    // Building the command tree would repeat global options under every
    // subcommand. Supply Clap's implicit help flag on the root only.
    let mut command = MoonBuildCli::command()
        .mut_arg("unstable_feature", |arg| {
            // clap-markdown ignores hide_default_value and omits the env variable.
            let env = arg.get_env().unwrap().to_string_lossy();
            let help = format!("{}. You can also set `{env}`.", arg.get_help().unwrap());
            arg.default_value(None).help(help)
        })
        .disable_help_flag(true)
        .arg(clap::arg!(-h --help "Print help"));

    // Keep the full installation guide in CLI help and publish it as a separate chapter.
    let completion = command.find_subcommand_mut("shell-completion").unwrap();
    let guide = completion
        .get_after_help()
        .unwrap()
        .to_string()
        .lines()
        .map(|line| line.strip_prefix("    ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n");
    let guide_path =
        std::path::PathBuf::from(&manifest_dir).join("../../docs/manual/src/shell-completion.md");
    expect_test::expect_file!(guide_path)
        .assert_eq(&format!("# Shell completion\n\n{}\n", guide.trim()));
    *completion = completion.clone().after_help(
        "For installation instructions, see <https://github.com/moonbitlang/moon/blob/main/docs/manual/src/shell-completion.md>.",
    );

    let markdown = clap_markdown::help_markdown_command(&command);
    let markdown = markdown.replace("Default value: `zsh`", "Default value: `<your shell>`");
    let markdown = markdown.replace("Default value: `bash`", "Default value: `<your shell>`");
    let markdown = markdown.replace("Default value: `fish`", "Default value: `<your shell>`");
    let markdown = markdown.replace(
        "Default value: `powershell`",
        "Default value: `<your shell>`",
    );
    let markdown = markdown.trim_end_matches('\n');
    let file_path =
        std::path::PathBuf::from(&manifest_dir).join("../../docs/manual-zh/src/commands.md");
    expect_test::expect_file!(file_path).assert_eq(markdown);
    let file_path =
        std::path::PathBuf::from(&manifest_dir).join("../../docs/manual/src/commands.md");
    expect_test::expect_file!(file_path).assert_eq(markdown);
}
