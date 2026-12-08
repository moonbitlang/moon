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

//! A number of random utilities useful for debugging the project

use crate::discover::DiscoverResult;
use crate::pkg_solve::PackageRelations;
use crate::{
    build_plan::{BuildPlan, BuildPlanActionKey, PackagePrebuildKey},
    model::{BuildPlanNode, WasmObject},
};
use moonutil::resolution::ModuleDependencyGraph;
use petgraph::Direction;
use std::io::{self, Write};

/// Print a module dependency graph as a DOT graph.
pub fn print_module_graph_dot(
    module_graph: &ModuleDependencyGraph,
    writer: &mut dyn Write,
) -> io::Result<()> {
    // Keep the exported DOT identifier stable across internal type renames.
    writeln!(writer, "digraph ResolvedEnv {{")?;
    writeln!(writer, "    rankdir=TB;")?;
    writeln!(writer, "    node [shape=box style=\"filled,rounded\"];")?;

    // Nodes: use ModuleId debug as ID and full source name as label
    for (id, src) in module_graph.all_modules_and_id() {
        let node_id = format!("{:?}", id);
        let src_str = src.to_string();

        // Split long paths into multiple lines for better readability
        let label = if src_str.len() > 30 {
            // Split on common path separators and join with \n
            let parts: Vec<&str> = src_str.split('/').collect();
            if parts.len() > 1 {
                let mut lines = Vec::new();
                let mut current_line = String::new();
                for part in parts {
                    if current_line.len() + part.len() + 1 > 20 && !current_line.is_empty() {
                        lines.push(current_line);
                        current_line = part.to_string();
                    } else {
                        if !current_line.is_empty() {
                            current_line.push('/');
                        }
                        current_line.push_str(part);
                    }
                }
                if !current_line.is_empty() {
                    lines.push(current_line);
                }
                lines.join("\\n")
            } else {
                src_str.replace('/', "\\n")
            }
        } else {
            src_str
        };

        // Color-code based on module type
        let color = match src.source() {
            moonutil::resolution::ModuleSourceKind::Local(_) => "lightgreen",
            moonutil::resolution::ModuleSourceKind::Registry => "lightblue",
            moonutil::resolution::ModuleSourceKind::Stdlib(_) => "lightgray",
            moonutil::resolution::ModuleSourceKind::SingleFile(_) => "orange",
        };

        writeln!(
            writer,
            "    \"{}\" [label=\"{}\" fillcolor=\"{}\"];",
            node_id, label, color
        )?;
    }

    // Edges: dependencies with module IDs and dependency key labels
    for (from, _) in module_graph.all_modules_and_id() {
        for (to, key) in module_graph.deps_keyed(from) {
            let from_id = format!("{:?}", from);
            let to_id = format!("{:?}", to);
            writeln!(
                writer,
                "    \"{}\" -> \"{}\" [label=\"{}\"];",
                from_id, to_id, key
            )?;
        }
    }
    writeln!(writer, "}}")?;
    Ok(())
}

/// Print package relations as a DOT graph, resolving package IDs to full names.
pub fn print_package_relations_dot(
    dep: &PackageRelations,
    packages: &DiscoverResult,
    writer: &mut dyn Write,
) -> io::Result<()> {
    // Keep the exported DOT identifier stable across internal type renames.
    writeln!(writer, "digraph DepRelationship {{")?;
    writeln!(writer, "    rankdir=TB;")?;
    writeln!(writer, "    node [shape=box style=\"filled,rounded\"];")?;

    // Nodes: use BuildTarget debug as ID, label with full package FQN and kind
    for target in dep.dep_graph.nodes() {
        let id = format!("{:?}@{:?}", target.package, target.kind);
        let fqn = packages.fqn(target.package);
        let fqn_str = fqn.to_string();

        // Split long package names into multiple lines for better readability
        let label = if fqn_str.len() > 25 {
            let parts: Vec<&str> = fqn_str.split('/').collect();
            if parts.len() > 1 {
                format!("{}\\n{:?}", parts.join("\\n"), target.kind)
            } else {
                format!("{}\\n{:?}", fqn_str, target.kind)
            }
        } else {
            format!("{}\\n{:?}", fqn_str, target.kind)
        };

        // Color-code based on target kind
        let color = match target.kind {
            crate::model::TargetKind::Source => "lightblue",
            crate::model::TargetKind::SubPackage => "lightgreen",
            crate::model::TargetKind::WhiteboxTest => "lightyellow",
            crate::model::TargetKind::BlackboxTest => "lightcoral",
            crate::model::TargetKind::InlineTest => "lightpink",
        };

        writeln!(
            writer,
            "    \"{}\" [label=\"{}\" fillcolor=\"{}\"];",
            id, label, color
        )?;
    }

    // Edges: use node IDs with alias label
    for from in dep.dep_graph.nodes() {
        for to in dep.dep_graph.neighbors_directed(from, Direction::Outgoing) {
            if let Some(edge) = dep.dep_graph.edge_weight(from, to) {
                let id_from = format!("{:?}@{:?}", from.package, from.kind);
                let id_to = format!("{:?}@{:?}", to.package, to.kind);
                writeln!(
                    writer,
                    "    \"{}\" -> \"{}\" [label=\"{}\"];",
                    id_from,
                    id_to,
                    edge.display_alias()
                )?;
            }
        }
    }
    writeln!(writer, "}}")?;
    Ok(())
}

impl BuildPlanNode {
    fn gen_node_id(&self) -> String {
        match self {
            BuildPlanNode::Check(target) => format!("{:?}@Check", target),
            BuildPlanNode::EmitProof(target) => format!("{:?}@EmitProof", target),
            BuildPlanNode::BuildCore(target) => format!("{:?}@BuildCore", target),
            BuildPlanNode::BuildCStub(target, index) => {
                format!("{:?}@BuildCStub_{}", target, index)
            }
            BuildPlanNode::ArchiveOrLinkCStubs(target) => format!("{:?}@ArchiveCStubs", target),
            BuildPlanNode::LinkCore(target) => format!("{:?}@LinkCore", target),
            BuildPlanNode::BuildWasmObject(object) => format!("{:?}@BuildWasmObject", object),
            BuildPlanNode::LinkWasmObjects(target) => format!("{:?}@LinkWasmObjects", target),
            BuildPlanNode::OptimizeWasm(target) => format!("{:?}@OptimizeWasm", target),
            BuildPlanNode::PrintWat(target) => format!("{:?}@PrintWat", target),
            BuildPlanNode::MakeExecutable(target) => format!("{:?}@MakeExecutable", target),
            BuildPlanNode::CompileGeneratedC(target) => {
                format!("{:?}@CompileGeneratedC", target)
            }
            BuildPlanNode::ArchiveForeignLibrary(package) => {
                format!("{:?}@ArchiveForeignLibrary", package)
            }
            BuildPlanNode::GenerateDsym(target) => format!("{:?}@GenerateDsym", target),
            BuildPlanNode::GenerateTestInfo(target) => format!("{:?}@GenerateTestInfo", target),
            BuildPlanNode::GenerateTestDriver(target) => format!("{:?}@GenerateTestDriver", target),
            BuildPlanNode::GenerateNodeTestPackageConfig(package) => {
                format!("{:?}@GenerateNodeTestPackageConfig", package)
            }
            BuildPlanNode::GenerateMbti(target) => format!("{:?}@GenerateMbti", target),
            BuildPlanNode::BuildRuntimeObject(index) => {
                format!("BuildRuntimeObject_{index}")
            }
            BuildPlanNode::BuildRuntimeLib => "BuildRuntimeLib".to_string(),
            BuildPlanNode::BuildDocs(module_id) => format!("{:?}@BuildDocs", module_id),
            BuildPlanNode::BuildVirtual(target) => format!("{:?}@BuildVirtual", target),
        }
    }

    fn gen_label(&self, module_graph: &ModuleDependencyGraph, packages: &DiscoverResult) -> String {
        match self {
            BuildPlanNode::Check(target) => {
                let fqn = packages.fqn(target.package);
                format!("{}\\nCheck", fqn)
            }
            BuildPlanNode::EmitProof(target) => {
                let fqn = packages.fqn(target.package);
                format!("{}\\nEmitProof", fqn)
            }
            BuildPlanNode::BuildCore(target) => {
                let fqn = packages.fqn(target.package);
                format!("{}\\nBuildCore", fqn)
            }
            BuildPlanNode::BuildCStub(target, index) => {
                let fqn = packages.fqn(*target);
                format!("{}\\nBuildCStub_{}", fqn, index)
            }
            BuildPlanNode::ArchiveOrLinkCStubs(target) => {
                let fqn = packages.fqn(*target);
                format!("{}\\nBuildCStubs", fqn)
            }
            BuildPlanNode::LinkCore(target) => {
                let fqn = packages.fqn(target.package);
                format!("{}\\nLinkCore", fqn)
            }
            BuildPlanNode::BuildWasmObject(WasmObject::Main(target)) => {
                let fqn = packages.fqn(target.package);
                format!("{}\\nBuildWasmMainObject", fqn)
            }
            BuildPlanNode::BuildWasmObject(WasmObject::Library(package)) => {
                let fqn = packages.fqn(*package);
                format!("{}\\nBuildWasmLibraryObject", fqn)
            }
            BuildPlanNode::LinkWasmObjects(target) => {
                let fqn = packages.fqn(target.package);
                format!("{}\\nLinkWasmObjects", fqn)
            }
            BuildPlanNode::OptimizeWasm(target) => {
                let fqn = packages.fqn(target.package);
                format!("{}\\nOptimizeWasm", fqn)
            }
            BuildPlanNode::PrintWat(target) => {
                let fqn = packages.fqn(target.package);
                format!("{}\\nPrintWat", fqn)
            }
            BuildPlanNode::MakeExecutable(target) => {
                let fqn = packages.fqn(target.package);
                format!("{}\\nMakeExecutable", fqn)
            }
            BuildPlanNode::CompileGeneratedC(target) => {
                let fqn = packages.fqn(target.package);
                format!("{}\\nCompileGeneratedC", fqn)
            }
            BuildPlanNode::ArchiveForeignLibrary(package) => {
                let fqn = packages.fqn(*package);
                format!("{}\\nArchiveForeignLibrary", fqn)
            }
            BuildPlanNode::GenerateDsym(target) => {
                let fqn = packages.fqn(target.package);
                format!("{}\\nGenerateDsym", fqn)
            }
            BuildPlanNode::GenerateTestInfo(target) => {
                let fqn = packages.fqn(target.package);
                format!("{}\\nGenerateTestInfo", fqn)
            }
            BuildPlanNode::GenerateTestDriver(target) => {
                let fqn = packages.fqn(target.package);
                format!("{}\\nGenerateTestDriver", fqn)
            }
            BuildPlanNode::GenerateNodeTestPackageConfig(package) => {
                let fqn = packages.fqn(*package);
                format!("{}\\nGenerateNodeTestPackageConfig", fqn)
            }
            BuildPlanNode::GenerateMbti(build_target) => {
                let fqn = packages.fqn(build_target.package);
                format!("{}\\nGenerateMbti", fqn)
            }
            BuildPlanNode::BuildRuntimeObject(index) => {
                format!("BuildRuntimeObject_{index}")
            }
            BuildPlanNode::BuildRuntimeLib => "BuildRuntimeLib".to_string(),
            BuildPlanNode::BuildDocs(module_id) => {
                let src = module_graph.module_source(*module_id);
                format!("{}\\nBuildDocs", src)
            }
            BuildPlanNode::BuildVirtual(package) => {
                let fqn = packages.fqn(*package);
                format!("{}\\nBuildVirtual", fqn)
            }
        }
    }

    fn gen_color(&self) -> &'static str {
        match self {
            BuildPlanNode::Check(_) => "lightblue",
            BuildPlanNode::EmitProof(_) => "lightgoldenrod2",
            BuildPlanNode::BuildCore(_) => "lightgreen",
            BuildPlanNode::BuildCStub(_, _) => "lightsalmon",
            BuildPlanNode::ArchiveOrLinkCStubs(_) => "lightyellow",
            BuildPlanNode::LinkCore(_) => "lightcoral",
            BuildPlanNode::BuildWasmObject(_) => "lightcoral",
            BuildPlanNode::LinkWasmObjects(_) => "lightpink",
            BuildPlanNode::OptimizeWasm(_) | BuildPlanNode::PrintWat(_) => "lightpink",
            BuildPlanNode::MakeExecutable(_) => "lightpink",
            BuildPlanNode::CompileGeneratedC(_) => "lightcoral",
            BuildPlanNode::ArchiveForeignLibrary(_) => "lightpink",
            BuildPlanNode::GenerateDsym(_) => "pink",
            BuildPlanNode::GenerateTestInfo(_) | BuildPlanNode::GenerateTestDriver(_) => {
                "lightgray"
            }
            BuildPlanNode::GenerateNodeTestPackageConfig(_) => "lightgray",
            BuildPlanNode::GenerateMbti(_) => "lightcyan",
            BuildPlanNode::BuildRuntimeObject(_) => "orange",
            BuildPlanNode::BuildRuntimeLib => "orange",
            BuildPlanNode::BuildDocs(_) => "lavender",
            BuildPlanNode::BuildVirtual(_) => "lightsteelblue",
        }
    }
}

impl BuildPlanActionKey {
    fn gen_node_id(&self) -> String {
        match self {
            Self::Backend(node) => node.gen_node_id(),
            Self::PackagePrebuild(PackagePrebuildKey {
                package,
                declaration_index,
            }) => format!("{package:?}@RunPrebuild_{declaration_index}"),
        }
    }

    fn gen_label(&self, module_graph: &ModuleDependencyGraph, packages: &DiscoverResult) -> String {
        match self {
            Self::Backend(node) => node.gen_label(module_graph, packages),
            Self::PackagePrebuild(PackagePrebuildKey {
                package,
                declaration_index,
            }) => format!(
                "{}\\nRunPrebuild_{}",
                packages.fqn(*package),
                declaration_index
            ),
        }
    }

    fn gen_color(&self) -> &'static str {
        match self {
            Self::Backend(node) => node.gen_color(),
            Self::PackagePrebuild(PackagePrebuildKey { .. }) => "khaki",
        }
    }
}

/// Print a build plan as a DOT graph, showing build nodes and their dependencies
pub fn print_build_plan_dot(
    build_plan: &BuildPlan,
    module_graph: &ModuleDependencyGraph,
    packages: &DiscoverResult,
    writer: &mut dyn Write,
) -> io::Result<()> {
    writeln!(writer, "digraph BuildPlan {{")?;
    writeln!(writer, "    rankdir=TB;")?;
    writeln!(writer, "    node [shape=box];")?;

    // Nodes: label both backend and package-prebuild actions.
    for action in build_plan.all_actions() {
        let node_id = action.gen_node_id();
        let label = action.gen_label(module_graph, packages);
        let color = action.gen_color();

        writeln!(
            writer,
            "    \"{}\" [label=\"{}\" fillcolor=\"{}\" style=\"filled\"];",
            node_id, label, color
        )?;
    }

    // Edges: artifact requirements between Build Plan actions.
    for action in build_plan.all_actions() {
        for dep in build_plan.dependency_actions(&action) {
            let node_id = action.gen_node_id();
            let dep_id = dep.gen_node_id();
            writeln!(writer, "    \"{}\" -> \"{}\";\n", node_id, dep_id)?;
        }
    }

    writeln!(writer, "}}")?;
    Ok(())
}
