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

//! Verify the validity of the package dependency graph.

use std::collections::{HashMap, HashSet, hash_map::Entry};

use indexmap::IndexSet;
use log::debug;
use moonutil::package::AllowExperimentalPackages;
use moonutil::resolution::ModuleId;
use moonutil::target::TargetBackend;
use petgraph::visit::IntoNodeIdentifiers;

use crate::{
    discover::DiscoverResult,
    model::{BuildTarget, PackageId, TargetKind},
    pkg_solve::{
        DepEdge,
        model::{ImportLoop, PackageRelations, PackageResolutionError},
    },
};
use moonutil::user_log::UserLog;

use super::model::MultipleError;

/// Verify this dependency graph and collect targets unsupported by the selected backend.
///
/// This function checks the following:
/// - No loops (except test imports, which don't currently have a workaround)
/// - Named aliases are unique within one package
pub(super) fn verify_and_compute_support(
    dep: &PackageRelations,
    packages: &DiscoverResult,
    root_modules: &[ModuleId],
    backend: TargetBackend,
    user_log: &UserLog,
) -> Result<HashSet<BuildTarget>, PackageResolutionError> {
    debug!("Verifying package dependency graph integrity");

    let mut errs = vec![];

    let unsupported_targets = match check_cycles_and_support(packages, dep, backend) {
        Ok(unsupported) => unsupported,
        Err(error) => {
            errs.push(error);
            HashSet::new()
        }
    };
    debug!("Done loop verification");

    verify_no_duplicated_alias(dep, packages, &mut errs);
    debug!("Done uniqueness verification");
    verify_no_forbidden_internal_imports(dep, packages, &mut errs);
    debug!("Done internal import verification");
    warn_main_package_dependencies(dep, packages, user_log);
    debug!("Done main package deprecation warnings");
    warn_experimental_package_dependencies(dep, packages, root_modules, user_log);
    debug!("Done experimental package warnings");

    debug!("Package dependency graph verification completed successfully");
    if errs.is_empty() {
        Ok(unsupported_targets)
    } else {
        Err(PackageResolutionError::Multiple(MultipleError(errs)))
    }
}

/// Check cycles and propagate backend support in the same depth-first traversal.
/// A cycle returns an error instead of publishing partial support results.
fn check_cycles_and_support(
    packages: &DiscoverResult,
    dep: &PackageRelations,
    backend: TargetBackend,
) -> Result<HashSet<BuildTarget>, PackageResolutionError> {
    // An indexed current-visiting path, for finding loops
    let mut path = IndexSet::new();
    // Work stack.
    let mut stack = Vec::new();
    // The visited list
    let mut vis = HashSet::new();
    let graph = &dep.dep_graph;
    let mut unsupported_targets = HashSet::new();

    // Loop through all nodes for starting
    for starting_node in graph.node_identifiers() {
        if vis.contains(&starting_node) {
            continue;
        }
        assert!(stack.is_empty(), "DFS starting with non-empty stack");

        // Begin DFS
        stack.push(WorkStackItem::new(starting_node));

        while let Some(it) = stack.pop() {
            if it.pop {
                assert_eq!(path.pop(), Some(it.node), "DFS path mismatch");
                // All dependencies have completed. Absence from the set now
                // means supported, so each node only needs its direct dependencies.
                if !packages
                    .get_package(it.node.package)
                    .effective_supported_targets
                    .contains(&backend)
                    || graph
                        .neighbors(it.node)
                        .any(|dependency| unsupported_targets.contains(&dependency))
                {
                    unsupported_targets.insert(it.node);
                }
                continue;
            }
            let node = it.node;

            // Check for loops
            if path.contains(&node) {
                // We found a loop, return an error
                let loop_path: Vec<_> = path
                    .into_iter()
                    .chain([node])
                    .map(|x| packages.fqn(x.package))
                    .collect();
                return Err(PackageResolutionError::ImportLoop {
                    loop_path: ImportLoop(loop_path),
                });
            }

            // Set visibility
            if !vis.insert(it.node) {
                // Already visited, skip
                continue;
            }

            // Add to the path
            path.insert(node);

            // Complete this node after its dependencies.
            stack.push(WorkStackItem::pop(node));

            // Push outgoing edges
            for target in graph.neighbors(node) {
                stack.push(WorkStackItem::new(target));
            }
        }
    }

    Ok(unsupported_targets)
}

struct WorkStackItem {
    node: BuildTarget,
    pop: bool,
}

impl WorkStackItem {
    /// A new item is pushed onto the stack
    fn new(node: BuildTarget) -> Self {
        Self { node, pop: false }
    }
    /// The item has been visited, the next visit should pop it from path
    fn pop(node: BuildTarget) -> Self {
        Self { node, pop: true }
    }
}

/// Verify that there's no duplicated named alias for each build node within the graph.
fn verify_no_duplicated_alias(
    dep: &PackageRelations,
    packages: &DiscoverResult,
    errs: &mut Vec<PackageResolutionError>,
) {
    let mut reported = HashSet::new();
    for node in dep.dep_graph.node_identifiers() {
        let mut first_bindings = HashMap::new();
        let mut repeats = Vec::new();
        for (_, to, edge) in dep
            .dep_graph
            .edges_directed(node, petgraph::Direction::Outgoing)
        {
            // Side-effect imports have no binding; the legacy "*" imports names unqualified.
            let Some(alias) = edge.alias.as_ref().filter(|name| name.as_str() != "*") else {
                continue;
            };
            let mut binding = (to, edge);
            match first_bindings.entry(alias) {
                Entry::Vacant(entry) => {
                    entry.insert(binding);
                }
                Entry::Occupied(mut entry) => {
                    // Graph iteration is not source order. Relate every repeated binding to
                    // the earliest written one, even when three or more imports share a name.
                    let position = |edge: &DepEdge| {
                        edge.declaration
                            .as_ref()
                            .map_or(usize::MAX, |d| d.path.bytes.start)
                    };
                    if position(edge) < position(entry.get().1) {
                        std::mem::swap(&mut binding, entry.get_mut());
                    }
                    repeats.push((alias, binding));
                }
            }
        }
        for (alias, (to, edge)) in repeats {
            let (first_to, first_edge) = first_bindings[alias];
            let declarations = match (
                &first_edge.declaration,
                &edge.declaration,
                packages.get_package(node.package).manifest_path.as_ref(),
            ) {
                (Some(first), Some(second), Some(path)) => {
                    // Source imports are inherited by tests. Report each written pair once.
                    if !reported.insert((
                        node.package,
                        first.path.bytes.start,
                        second.path.bytes.start,
                    )) {
                        continue;
                    }
                    Some(Box::new((
                        path.clone(),
                        [std::sync::Arc::clone(first), std::sync::Arc::clone(second)],
                    )))
                }
                _ => None,
            };
            errs.push(PackageResolutionError::ConflictingImportAlias {
                alias: alias.to_string(),
                package_node: node,
                package_fqn: packages.fqn(node.package).into(),
                first_import_node: first_to,
                first_import: packages.fqn(first_to.package).into(),
                first_import_kind: first_edge.kind,
                second_import_node: to,
                second_import: packages.fqn(to.package).into(),
                second_import_kind: edge.kind,
                declarations,
            });
        }
    }
}

/// Verify no forbidden internal imports between package pairs.
fn verify_no_forbidden_internal_imports(
    dep: &PackageRelations,
    packages: &DiscoverResult,
    errs: &mut Vec<PackageResolutionError>,
) {
    // De-duplicate by (importer package, dependency package) so we don't spam
    // errors for different target kinds of the same package pair.
    let mut seen: HashSet<(PackageId, PackageId)> = HashSet::new();

    for node in dep.dep_graph.node_identifiers() {
        for (from, to, _edge) in dep
            .dep_graph
            .edges_directed(node, petgraph::Direction::Outgoing)
        {
            let pair = (from.package, to.package);
            if !seen.insert(pair) {
                continue;
            }

            let importer_pkg = packages.get_package(from.package);
            let dependency_pkg = packages.get_package(to.package);

            let same_module = importer_pkg.module == dependency_pkg.module;
            let importer_path = importer_pkg.fqn.package();
            let dependency_path = dependency_pkg.fqn.package();

            if !importer_path.can_import(dependency_path, same_module) {
                errs.push(PackageResolutionError::InternalImportForbidden {
                    importer_node: from,
                    importer: packages.fqn(from.package).into(),
                    dependency_node: to,
                    dependency: packages.fqn(to.package).into(),
                });
            }
        }
    }
}

fn warn_experimental_package_dependencies(
    dep: &PackageRelations,
    packages: &DiscoverResult,
    root_modules: &[ModuleId],
    user_log: &UserLog,
) {
    // Source imports also create test-target edges. Warn once per package pair,
    // excluding the implicit dependency from a package's tests to its own source.
    let mut seen = HashSet::new();
    for (from, to, _) in dep.dep_graph.all_edges() {
        if from.package == to.package || !seen.insert((from.package, to.package)) {
            continue;
        }
        let dependency = packages.get_package(to.package);
        if !dependency.raw.experimental {
            continue;
        }
        let importer = packages.get_package(from.package);
        // Dependency-internal imports are for that module's author to acknowledge.
        if !root_modules.contains(&importer.module) {
            continue;
        }
        let dependency_name = dependency.fqn.to_string();
        let allowed = match &importer.raw.allow_experimental_packages {
            Some(AllowExperimentalPackages::Bool(allowed)) => *allowed,
            Some(AllowExperimentalPackages::Packages(names)) => names.contains(&dependency_name),
            None => false,
        };
        if !allowed {
            user_log.warn(format!(
                "Package `{}` depends on experimental package `{dependency_name}`. \
Set `options(\"allow-experimental-packages\": [\"{dependency_name}\"])` in the importing package's moon.pkg to acknowledge this dependency.",
                importer.fqn,
            ));
        }
    }
}

fn warn_main_package_dependencies(
    dep: &PackageRelations,
    packages: &DiscoverResult,
    user_log: &UserLog,
) {
    let mut seen: HashSet<(PackageId, PackageId, TargetKind)> = HashSet::new();

    for node in dep.dep_graph.node_identifiers() {
        for (from, to, edge) in dep
            .dep_graph
            .edges_directed(node, petgraph::Direction::Outgoing)
        {
            if from.package == to.package {
                continue;
            }

            if !matches!(
                edge.kind,
                TargetKind::Source | TargetKind::WhiteboxTest | TargetKind::BlackboxTest
            ) {
                continue;
            }

            let dependency_pkg = packages.get_package(to.package);
            if !dependency_pkg.raw.is_main {
                continue;
            }

            if !seen.insert((from.package, to.package, edge.kind)) {
                continue;
            }

            let importer_pkg = packages.get_package(from.package);
            let import_field = match edge.kind {
                TargetKind::Source => "import",
                TargetKind::WhiteboxTest => "wbtest-import",
                TargetKind::BlackboxTest => "test-import",
                _ => unreachable!("only package import fields should reach this warning"),
            };

            user_log.warn(format!(
                "Package `{}` depends on main package `{}` via `{}` in package directory \"{}\". \
This dependency will become an error in a future release. \
Move reusable APIs into a non-main package and keep main packages as entrypoints.",
                importer_pkg.fqn,
                dependency_pkg.fqn,
                import_field,
                importer_pkg.root_path.display(),
            ));
        }
    }
}
