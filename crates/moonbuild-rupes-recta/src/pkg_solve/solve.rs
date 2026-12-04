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

use log::{debug, trace};
use moonutil::constants::{
    MOONBITLANG_CORE_BUILTIN, MOONBITLANG_CORE_PRELUDE, MOONBITLANG_COVERAGE,
};
use moonutil::resolution::{ModuleDependencyGraph, ModuleId};
use moonutil::target::TargetBackend;
use tracing::info;

use super::model::{DepEdge, PackageRelations, PackageResolutionError};
use crate::{
    discover::{DiscoverResult, DiscoveredPackage},
    model::{PackageId, TargetKind},
    pkg_solve::model::VirtualUser,
    special_cases::{CORE_MODULE_TUPLE, self_coverage},
};
use moonutil::diagnostic::{ManifestWarning, UNUSED_PACKAGE};

/// Working state for constructing package imports and virtual-package relationships.
struct PackageGraphBuilder<'a> {
    modules: &'a ModuleDependencyGraph,
    packages: &'a DiscoverResult,
    relations: PackageRelations,
    inject_coverage: bool,
    backend: TargetBackend,
    warnings: &'a mut Vec<ManifestWarning>,
}

pub(super) fn solve_only(
    modules: &ModuleDependencyGraph,
    packages: &DiscoverResult,
    enable_coverage: bool,
    backend: TargetBackend,
    warnings: &mut Vec<ManifestWarning>,
) -> Result<PackageRelations, PackageResolutionError> {
    // Injected toolchains must supply the implicit imports. Local core
    // development can intentionally contain only a subset of core packages.
    if let Some(stdlib) = modules.stdlib() {
        for package in [MOONBITLANG_CORE_BUILTIN, MOONBITLANG_CORE_PRELUDE]
            .into_iter()
            .chain(enable_coverage.then_some(MOONBITLANG_COVERAGE))
        {
            if packages
                .get_package_id_by_name(package)
                .is_none_or(|id| packages.get_package(id).module != stdlib)
            {
                return Err(PackageResolutionError::MissingStdlibPackage { package });
            }
        }
    }

    debug!(
        "Building dependency resolution structures for {} packages",
        packages.package_count()
    );

    let mut builder = PackageGraphBuilder {
        modules,
        packages,
        relations: PackageRelations::default(),
        inject_coverage: enable_coverage,
        backend,
        warnings,
    };

    debug!("Processing packages for dependency resolution");
    for (mid, _) in modules.all_modules_and_id() {
        let Some(pkgs) = packages.packages_for_module(mid) else {
            trace!("No packages found for module {:?}", mid);
            continue;
        };

        for &pid in pkgs.values() {
            solve_one_package_virtual_impl(&mut builder, mid, pid)?;
        }
    }

    for (mid, _) in modules.all_modules_and_id() {
        let Some(pkgs) = packages.packages_for_module(mid) else {
            trace!("No packages found for module {:?}", mid);
            continue;
        };

        trace!("Processing packages for module {:?}", mid);
        for &pid in pkgs.values() {
            solve_one_package(&mut builder, mid, pid)?;
        }
    }
    debug!("Processed packages");

    let PackageGraphBuilder { relations, .. } = builder;

    debug!(
        "Dependency resolution completed with {} nodes and {} edges",
        relations.dep_graph.node_count(),
        relations.dep_graph.edge_count()
    );
    Ok(relations)
}

/// Solve the virtual package implementation (and only this field) for a given package.
///
/// MAINTAINERS: This part is split into a separate pass because the main
/// resolving path of one package may depend on the virtual implementation
/// information of other packages. Thus, we need to ensure all virtual
/// implementations are resolved before we start the main solving pass.
fn solve_one_package_virtual_impl(
    builder: &mut PackageGraphBuilder<'_>,
    mid: ModuleId,
    pid: PackageId,
) -> Result<(), PackageResolutionError> {
    let pkg_data = builder.packages.get_package(pid);
    trace!(
        "Solving virtual package implementations for package {:?} in module {:?}: {}",
        pid,
        mid,
        pkg_data.fqn.package()
    );

    let v_impl = pkg_data.raw.implement.as_deref();
    if let Some(v_impl) = v_impl {
        let (impl_pid, impl_data) = resolve_import_raw(builder, mid, pid, v_impl, None)?;

        if !impl_data.is_virtual() {
            return Err(PackageResolutionError::ImplementTargetNotVirtual {
                package: pkg_data.fqn.clone().into(),
                implements: impl_data.fqn.clone().into(),
            });
        }
        builder.relations.virt_impl.insert(pid, impl_pid);
    }

    Ok(())
}

/// Solve related dependency information for one package.
fn solve_one_package(
    builder: &mut PackageGraphBuilder<'_>,
    mid: ModuleId,
    pid: PackageId,
) -> Result<(), PackageResolutionError> {
    let pkg_data = builder.packages.get_package(pid);
    trace!(
        "Solving package {:?} in module {:?}: {}",
        pid,
        mid,
        pkg_data.fqn.package()
    );

    // Gotcha: This part adds import edges based on different fields of the
    // package declaration, i.e. given each import list (regular imports,
    // whitebox test imports, etc.), which packages should use this import list.
    // This is a transpose of what we usually do (given a package kind, import
    // from the given fields).
    //
    // The reason for this is mainly the efficiency. Adding the same import into
    // multiple targets reduces redundant calculation about the alias,

    let import_groups = [
        (&pkg_data.raw.imports, TargetKind::Source),
        (&pkg_data.raw.wbtest_imports, TargetKind::WhiteboxTest),
        (&pkg_data.raw.test_imports, TargetKind::BlackboxTest),
    ]
    .into_iter()
    .chain(
        pkg_data
            .raw
            .sub_package
            .as_ref()
            .map(|sub| (&sub.import, TargetKind::SubPackage)),
    );
    for (imports, kind) in import_groups {
        trace!("Processing {:?} imports", kind);
        for import in imports {
            if !import.supports_backend(builder.backend) {
                continue;
            }
            let resolved = resolve_import(builder, mid, pid, import)?;
            add_dep_edges_for_import(builder, pid, resolved, kind);
        }
    }

    // Black box tests also add the source package as an import
    insert_black_box_dep(builder, pid, pkg_data);

    inject_implicit_stdlib_usage(builder, pid);
    if builder.inject_coverage {
        inject_coverage_usage(builder, pid);
    }

    let virtual_info = resolve_virtual_usages(builder, pid, pkg_data)?;
    if let Some(vu) = virtual_info {
        builder.relations.virtual_users.insert(pid, vu);
    }

    trace!("Completed solving package {:?}", pid);
    Ok(())
}

/// Add the dependency from black box test to source package.
///
/// The dependency edge will be created with the default short alias of the
/// source package. On collision, use the imported package's full name for its
/// alias in every module. Warn when the importing package belongs to the project.
fn insert_black_box_dep(
    builder: &mut PackageGraphBuilder<'_>,
    pid: PackageId,
    pkg_data: &DiscoveredPackage,
) {
    let short_alias = pkg_data.fqn.short_alias_owned();
    let mut violating = None;

    // Check for violation
    //
    // FIXME: Should this live here or in `verify.rs`?
    // But `verify.rs` should be immutable, which means we can't do the
    // replacement immediately when we find a violation.
    for (f, t, edge) in builder.relations.dep_graph.edges_directed(
        pid.build_target(TargetKind::BlackboxTest),
        petgraph::Direction::Outgoing,
    ) {
        if t == pid.build_target(TargetKind::Source) {
            // If the edge points to the source package, we don't need to do
            // anything -- the edge is already inserted, nothing more to check.
            return;
        } else if edge.alias.as_ref() == Some(&short_alias) {
            // Otherwise, if the edge has the same short alias, we have a violation.
            violating = Some((f, t, edge));
            break;
        }
    }

    // Print about the violation and replace
    //
    // Note: If there are multiple violations, we only handle one of them.
    // This is because multiple packages with the same short alias is already
    // an error, so resolving it doesn't make much sense (and it fixes/hides the
    // error instead).
    if let Some((f, t, edge)) = violating {
        let violating_pkg = builder.packages.get_package(t.package);
        if builder.modules.is_project_owned(pkg_data.module) {
            let declaration = edge.declaration.as_deref();
            let module = builder.packages.module_info(pkg_data.module);
            builder.warnings.push(ManifestWarning {
                code: UNUSED_PACKAGE,
                path: match builder.modules.module_source(pkg_data.module).source() {
                    moonutil::resolution::ModuleSourceKind::SingleFile(path) => path.clone(),
                    _ => pkg_data.config_path(),
                },
                span: declaration.map(|decl| decl.alias.as_ref().unwrap_or(&decl.path).clone()),
                message: format!(
                    "Blackbox tests implicitly import `{}` as `@{}`. Give `{}` a different alias.",
                    pkg_data.fqn, short_alias, violating_pkg.fqn
                ),
                warn_list: format!(
                    "{}{}",
                    module.warn_list.as_deref().unwrap_or_default(),
                    pkg_data.raw.warn_list.as_deref().unwrap_or_default()
                ),
                fix: None,
            });
        }
        // replace the existing one's alias with its full name
        let new_alias = arcstr::format!("{}", violating_pkg.fqn);
        trace!(
            "Replacing existing alias '{}' with '{}' for package {:?}",
            edge.display_alias(),
            new_alias,
            t.package
        );
        builder.relations.dep_graph.add_edge(
            f,
            t,
            DepEdge {
                alias: Some(new_alias.substr(..)),
                declaration: None,
                ..edge.clone()
            },
        );
    }

    // Finally, add the edge from black box test to source package
    builder.relations.dep_graph.add_edge(
        pid.build_target(TargetKind::BlackboxTest),
        pid.build_target(TargetKind::Source),
        DepEdge {
            alias: Some(short_alias),
            import_all: false,
            kind: TargetKind::BlackboxTest,
            declaration: None,
        },
    );
}

/// Grouped necessary information about an import
struct ResolvedImport<'a> {
    path: &'a moonutil::package::ImportPath,
    package_id: PackageId,
    target_is_subpackage: bool,
    alias: Option<&'a str>,
    import_all: bool,
}

/// Resolve one import item for a given package.
#[allow(clippy::too_many_arguments)]
fn resolve_import<'a>(
    builder: &mut PackageGraphBuilder<'a>,
    mid: ModuleId,
    pid: PackageId,
    import: &'a moonutil::package::Import,
) -> Result<ResolvedImport<'a>, PackageResolutionError> {
    let path = import.path();
    let (import_pid, imported) = resolve_import_raw(
        builder,
        mid,
        pid,
        &path.text,
        path.location.as_ref().map(|spans| &spans.path),
    )?;

    // A virtual package implementation cannot be imported
    if imported.is_virtual_impl() {
        debug!(
            "Import '{}' is a virtual package, cannot be imported directly",
            path.text
        );
        return Err(PackageResolutionError::CannotImportVirtualImplementation {
            package: builder.packages.fqn(pid).clone().into(),
            dependency: imported.fqn.clone().into(),
        });
    }

    let (declared_alias, import_all, target_is_subpackage) = match import {
        moonutil::package::Import::Simple(_) => (None, false, false),
        moonutil::package::Import::Alias {
            alias,
            import_all,
            sub_package,
            ..
        } => (alias.as_deref(), *import_all, *sub_package),
    };
    let alias = match declared_alias {
        Some("_") if !import_all => None,
        Some(name) => Some(name),
        None => Some(imported.fqn.short_alias()),
    };

    trace!(
        "Import alias determined as {:?}, import_all={}, is_subpackage={}",
        alias, import_all, target_is_subpackage
    );

    Ok(ResolvedImport {
        path,
        package_id: import_pid,
        target_is_subpackage,
        alias,
        import_all,
    })
}

/// Resolve a package from its import source string, with minimal validation.
fn resolve_import_raw<'a>(
    builder: &mut PackageGraphBuilder<'a>,
    mid: ModuleId,
    pid: PackageId,
    import_source: &str,
    location: Option<&moonutil::moon_pkg::Span>,
) -> Result<(PackageId, &'a DiscoveredPackage), PackageResolutionError> {
    trace!("Resolving import '{}' for package {:?}", import_source, pid);

    let Some(import_pid) = builder.packages.get_package_id_by_name(import_source) else {
        debug!(
            "Import '{}' not found in reverse mapping for package {:?}",
            import_source, pid
        );
        return Err(PackageResolutionError::ImportNotFound {
            import: import_source.to_owned(),
            package_fqn: builder.packages.fqn(pid).into(),
            location: location
                .zip(builder.packages.get_package(pid).manifest_path.as_ref())
                .map(|(location, path)| Box::new((path.clone(), location.clone()))),
        });
    };

    let imported = builder.packages.get_package(import_pid);
    let import_mid = imported.module;

    trace!(
        "Import '{}' resolved to module {:?}, package {:?}",
        import_source, import_mid, import_pid
    );

    if import_mid != mid
        && builder
            .modules
            .graph()
            .edge_weight(mid, import_mid)
            .is_none()
    {
        debug!(
            "Import '{}' module {:?} not imported by current module {:?}",
            import_source, import_mid, mid
        );
        return Err(PackageResolutionError::ImportNotImportedByModule {
            import: imported.fqn.clone().into(),
            module: builder.modules.module_source(mid).clone(),
            pkg: builder.packages.get_package(pid).fqn.package().clone(),
        });
    }

    Ok((import_pid, imported))
}

/// Insert dependency edges for one resolved import.
fn add_dep_edges_for_import(
    builder: &mut PackageGraphBuilder,
    pid: PackageId,
    import: ResolvedImport,
    import_source_kind: TargetKind,
) {
    // Insert edges
    let targets = dep_edge_source_from_targets(import_source_kind);
    trace!(
        "Adding dependency edges for import '{:?}' ({:?})",
        import.package_id, targets
    );
    for package_target in targets {
        let import_kind = if import.target_is_subpackage {
            TargetKind::SubPackage
        } else {
            TargetKind::Source
        };

        let dependency = import.package_id.build_target(import_kind);
        let package = pid.build_target(*package_target);

        trace!(
            "Adding edge: {:?} -> {:?} (alias: {:?}, import_all={})",
            package, dependency, import.alias, import.import_all
        );

        builder.relations.dep_graph.add_edge(
            package,
            dependency,
            DepEdge {
                alias: import.alias.map(Into::into),
                import_all: import.import_all,
                kind: import_source_kind,
                declaration: import.path.location.clone(),
            },
        );
    }
}

/// Get the source nodes that will need to be added, depending on the import
/// field kind. See body of [`solve_one_package`] for more info.
///
/// We're reusing the [`TargetKind`] enum here, which might not be a good idea.
/// Specifically, Inline Tests don't have their own import. Maybe we should use
/// a separate enum to represent this.
fn dep_edge_source_from_targets(kind: TargetKind) -> &'static [TargetKind] {
    match kind {
        TargetKind::Source => &[
            TargetKind::Source,
            TargetKind::InlineTest,
            TargetKind::WhiteboxTest,
            TargetKind::BlackboxTest,
        ],
        TargetKind::InlineTest => panic!("Inline tests don't have their separate import list."),
        TargetKind::WhiteboxTest => &[TargetKind::WhiteboxTest],
        TargetKind::BlackboxTest => &[TargetKind::BlackboxTest],
        TargetKind::SubPackage => &[TargetKind::SubPackage],
    }
}

/// Resolve the virtual package usages for a specific package, and returns the
/// side table to insert of needed.
fn resolve_virtual_usages(
    builder: &mut PackageGraphBuilder,
    pid: PackageId,
    pkg: &DiscoveredPackage,
) -> Result<Option<VirtualUser>, PackageResolutionError> {
    // For each override, check its implementation
    let mut v_user: Option<VirtualUser> = None;
    for over in pkg.raw.overrides.iter().flatten() {
        let (over_pid, over_pkg) = resolve_import_raw(builder, pkg.module, pid, over, None)?;

        // Check if it's implementing a virtual package
        let Some(&over_target) = builder.relations.virt_impl.get(over_pid) else {
            return Err(PackageResolutionError::OverrideNotImplementor {
                package: pkg.fqn.clone().into(),
                virtual_override: over_pkg.fqn.clone().into(),
            });
        };

        // Insert this override into user graph
        let user = v_user.get_or_insert_with(Default::default);
        if let Some(existing) = user.overrides.insert(over_target, over_pid) {
            return Err(PackageResolutionError::VirtualOverrideConflict {
                package: pkg.fqn.clone().into(),
                virtual_pkg: builder.packages.fqn(over_target).into(),
                first_override: builder.packages.fqn(existing).into(),
                second_override: over_pkg.fqn.clone().into(),
            });
        }
    }

    Ok(v_user)
}

/// Inject the dependency to `moonbitlang/core/coverage` for packages using an
/// external coverage runtime.
///
/// Blackbox test drivers also collect coverage, although blackbox compilation
/// itself is not instrumented. Third-party instrumentation is filtered during
/// lowering rather than when establishing these dependencies.
fn inject_coverage_usage(builder: &mut PackageGraphBuilder<'_>, pid: PackageId) {
    let pkg = builder.packages.get_package(pid);

    // Resolve coverage package id
    let Some(cov_pid) = builder
        .packages
        .get_package_id_by_name(MOONBITLANG_COVERAGE)
    else {
        return;
    };

    if self_coverage::uses_self_runtime(&pkg.fqn) {
        return;
    }

    info!("Injecting coverage usage for package {:?}", pkg.fqn);

    for &kind in &[
        TargetKind::Source,
        TargetKind::InlineTest,
        TargetKind::WhiteboxTest,
        TargetKind::BlackboxTest,
    ] {
        builder.relations.dep_graph.add_edge(
            pid.build_target(kind),
            cov_pid.build_target(TargetKind::Source),
            DepEdge {
                alias: Some("coverage".into()),
                import_all: false,
                kind,
                declaration: None,
            },
        );
    }
}

/// Inject the dependencies to `moonbitlang/core/prelude` and
/// `moonbitlang/core/builtin` for every non-stdlib package.
///
/// The prelude package provides common definitions that should be available to all
/// user packages without explicit import. `builtin` is injected as well because
/// of how prelude re-exports types; see the comment on its entry below.
fn inject_implicit_stdlib_usage(builder: &mut PackageGraphBuilder<'_>, pid: PackageId) {
    let pkg = builder.packages.get_package(pid);

    // Skip stdlib packages - they import what they need explicitly
    if pkg.is_stdlib {
        return;
    }

    // Also skip packages in moonbitlang/core module (defensive check)
    if pkg.fqn.module().name() == &CORE_MODULE_TUPLE {
        return;
    }

    trace!("Injecting implicit stdlib usage for package {:?}", pid);

    for (name, alias) in [
        (MOONBITLANG_CORE_PRELUDE, "prelude"),
        // Prelude re-exports types defined in `builtin` (e.g.
        // `pub using @builtin {type Failure}`), but a type's constructors
        // stay with its definition. Without `-std-path`, `moonc` only sees
        // `builtin.mi` through an explicit `-i`, so constructors such as
        // `Failure(..)` would be unresolved unless `builtin` is imported too.
        // Keep builtin's full name as its alias so user imports can use
        // `builtin` without colliding with the implicit dependency.
        (MOONBITLANG_CORE_BUILTIN, MOONBITLANG_CORE_BUILTIN),
    ] {
        let Some(implicit_pid) = builder.packages.get_package_id_by_name(name) else {
            continue; // no-std scenario
        };
        for &kind in &[
            TargetKind::Source,
            TargetKind::InlineTest,
            TargetKind::WhiteboxTest,
            TargetKind::BlackboxTest,
        ] {
            let (from, to) = (
                pid.build_target(kind),
                implicit_pid.build_target(TargetKind::Source),
            );
            // Preserve explicit bindings. A side-effect declaration still needs
            // the implicit interface for builtin types and generated test drivers.
            if let Some(edge) = builder.relations.dep_graph.edge_weight_mut(from, to) {
                if edge.alias.is_none() {
                    edge.alias = Some(alias.into());
                    edge.declaration = None;
                }
                continue;
            }
            builder.relations.dep_graph.add_edge(
                from,
                to,
                DepEdge {
                    alias: Some(alias.into()),
                    import_all: false,
                    kind,
                    declaration: None,
                },
            );
        }
    }
}
