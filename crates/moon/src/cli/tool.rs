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

pub(super) mod archive;
pub(super) mod compile_zst_c;
pub(super) mod demangle;
pub(super) mod embed;
pub(super) mod exec;
pub(super) mod format_and_diff;
pub(super) mod format_workspace;
pub(super) mod generate_node_test_package_config;
pub(super) mod migrate_manifest;

use crate::cli::UniversalFlags;
use anyhow::Context;
use archive::*;
use compile_zst_c::*;
use demangle::*;
use embed::*;
use format_and_diff::*;
use format_workspace::*;
use generate_node_test_package_config::*;
use migrate_manifest::*;
use std::path::PathBuf;

#[derive(Debug, clap::Parser)]
pub(super) struct ToolSubcommand {
    #[clap(subcommand)]
    pub subcommand: ToolSubcommands,
}

#[derive(Debug, clap::Parser)]
pub(super) enum ToolSubcommands {
    #[clap(hide = true)]
    Archive(ArchiveSubcommand),
    #[clap(hide = true)]
    CompileZstC(CompileZstCSubcommand),
    /// Disassemble a linked Wasm module.
    #[clap(hide = true)]
    PrintWat {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
    FormatAndDiff(FormatAndDiffSubcommand),
    FormatWorkspace(FormatWorkspaceSubcommand),
    #[clap(hide = true)]
    GenerateNodeTestPackageConfig(GenerateNodeTestPackageConfigSubcommand),
    #[clap(hide = true)]
    MigrateManifest(MigrateManifestSubcommand),
    Embed(Embed),
    Demangle(DemangleSubcommand),
}

pub(super) fn run_tool(cli: &UniversalFlags, cmd: ToolSubcommand) -> anyhow::Result<i32> {
    match cmd.subcommand {
        ToolSubcommands::Archive(subcmd) => run_archive(cli, subcmd),
        ToolSubcommands::CompileZstC(subcmd) => run_compile_zst_c(cli, subcmd),
        ToolSubcommands::PrintWat { input, output } => {
            anyhow::ensure!(!cli.dry_run, "dry-run is not supported for tool print-wat");
            let wat = wasmprinter::print_file(&input)
                .with_context(|| format!("failed to disassemble {}", input.display()))?;
            std::fs::write(&output, wat)
                .with_context(|| format!("failed to write {}", output.display()))?;
            Ok(0)
        }
        ToolSubcommands::FormatAndDiff(subcmd) => run_format_and_diff(subcmd),
        ToolSubcommands::FormatWorkspace(subcmd) => run_format_workspace(subcmd),
        ToolSubcommands::GenerateNodeTestPackageConfig(subcmd) => {
            generate_node_test_package_config(cli, subcmd)
        }
        ToolSubcommands::MigrateManifest(subcmd) => run_migrate_manifest(subcmd),
        ToolSubcommands::Embed(subcmd) => run_embed(subcmd),
        ToolSubcommands::Demangle(subcmd) => Ok(run_demangle(subcmd)),
    }
}
