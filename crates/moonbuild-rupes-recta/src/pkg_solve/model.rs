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

use std::{collections::HashSet, path::PathBuf, sync::Arc};

use moonutil::{
    diagnostic::INVALID_MOON_PKG_CONFIG,
    manifest::{ManifestFieldError, ManifestFieldLabel},
    moon_pkg::ImportSpans,
    resolution::ModuleSource,
};
use petgraph::prelude::DiGraphMap;
use slotmap::SparseSecondaryMap;

use crate::{
    model::{BuildTarget, PackageId, TargetKind},
    pkg_name::{PackageFQN, PackageFQNWithSource, PackagePath},
};

#[derive(Debug, Clone)]
pub struct DepEdge {
    /// The resolved alias. An explicit `@_` side-effect import has no binding.
    pub alias: Option<arcstr::Substr>,
    /// Whether this dependency imports all names unqualified in addition to
    /// exposing the package through its alias.
    pub import_all: bool,
    /// The kind of the import, whether it's a imported for source, test, or others.
    pub kind: TargetKind,
    /// The import that supplied this binding; inferred build-system bindings have no declaration.
    pub declaration: Option<Arc<ImportSpans>>,
}

impl DepEdge {
    /// Alias spelling used when reporting the dependency in trees and metadata.
    pub fn display_alias(&self) -> &str {
        self.alias.as_deref().unwrap_or("_")
    }
}

/// Represents resolved virtual package user information.
#[derive(Clone, Debug, Default)]
pub struct VirtualUser {
    /// The list of virtual package overridings this user applies.
    ///
    /// This is a map from the virtual package to the actual package that
    /// implements it. If the virtual package has a default, it is not included
    /// in this map.
    pub overrides: SparseSecondaryMap<PackageId, PackageId>,
}

/// Imports between package build targets, virtual-package associations, and backend support.
#[derive(Clone, Debug, Default)]
pub struct PackageRelations {
    /// A graph with build targets as nodes and dependency relationship as edges.
    ///
    /// The edges should point from dependent (downstream) to dependency (upstream).
    pub dep_graph: DiGraphMap<BuildTarget, DepEdge>,

    /// A map from package to the resolved virtual packages it uses, if any.
    ///
    /// If a package uses virtual packages but does not have an entry in this
    /// map, it means it uses the default implementations of all virtual
    /// packages. This is because a virtual package with default implementation
    /// is the same as a normal package.
    pub virtual_users: SparseSecondaryMap<PackageId, VirtualUser>,

    /// A map from package to the virtual package it implements, if any.
    pub virt_impl: SparseSecondaryMap<PackageId, PackageId>,

    /// Targets whose own declaration or active transitive dependencies do not
    /// support the backend used to resolve this relationship.
    ///
    /// Other backends may activate different imports and must be checked using
    /// their own package relationships.
    pub unsupported_targets: HashSet<BuildTarget>,
}

#[derive(Debug, thiserror::Error)]
pub enum PackageResolutionError {
    #[error(
        "toolchain is incomplete: missing standard-library package `{package}`; \
         reinstall the toolchain or check MOON_CORE_OVERRIDE"
    )]
    MissingStdlibPackage { package: &'static str },

    #[error("Cannot find import '{import}' in {package_fqn}")]
    ImportNotFound {
        import: String,
        package_fqn: PackageFQNWithSource,
        location: Option<Box<(PathBuf, moonutil::moon_pkg::Span)>>,
    },

    #[error(
        "Import {import} exists in global environment, 
        but its containing module is not imported by {module}, \
        thus cannot be imported by its package '{pkg}'"
    )]
    ImportNotImportedByModule {
        import: PackageFQNWithSource,
        module: ModuleSource,
        pkg: PackagePath,
    },

    #[error("Import loop detected: {loop_path}")]
    ImportLoop { loop_path: ImportLoop },

    #[error(
        "Conflicting import alias: \
        Both {first_import} ({first_import_kind:?}) and {second_import} ({second_import_kind:?}) \
        are imported into {package_fqn} with the same alias '{alias}'."
    )]
    ConflictingImportAlias {
        alias: String,
        package_node: BuildTarget,
        package_fqn: PackageFQNWithSource,
        first_import_node: BuildTarget,
        first_import: PackageFQNWithSource,
        first_import_kind: TargetKind,
        second_import_node: BuildTarget,
        second_import: PackageFQNWithSource,
        second_import_kind: TargetKind,
        /// Earlier and later declarations in the importing manifest.
        declarations: Option<Box<(PathBuf, [Arc<ImportSpans>; 2])>>,
    },

    #[error(
        "Package {package} tries to import {dependency}, \
        but the latter is an implementation of a virtual package, \
        and thus cannot be imported directly."
    )]
    CannotImportVirtualImplementation {
        package: PackageFQNWithSource,
        dependency: PackageFQNWithSource,
    },

    #[error(
        "Package {package} declares implementation target {implements}, \
        but it is not a virtual package."
    )]
    ImplementTargetNotVirtual {
        package: PackageFQNWithSource,
        implements: PackageFQNWithSource,
    },

    #[error(
        "Package {package} declares a virtual override {virtual_override}, \
        but that package is not implementing a virtual package."
    )]
    OverrideNotImplementor {
        package: PackageFQNWithSource,
        virtual_override: PackageFQNWithSource,
    },

    #[error(
        "Virtual package {virtual_pkg} is overridden twice in package {package}: \
        first by {first_override} and again by {second_override}."
    )]
    VirtualOverrideConflict {
        package: PackageFQNWithSource,
        virtual_pkg: PackageFQNWithSource,
        first_override: PackageFQNWithSource,
        second_override: PackageFQNWithSource,
    },

    #[error(
        "Cannot import internal package {dependency} in {importer} \
        due to internal visibility rules"
    )]
    InternalImportForbidden {
        importer_node: BuildTarget,
        importer: PackageFQNWithSource,
        dependency_node: BuildTarget,
        dependency: PackageFQNWithSource,
    },

    #[error("Multiple errors occurred during package solving:\n{0}")]
    Multiple(MultipleError),
}

impl PackageResolutionError {
    pub fn manifest_diagnostic(&self) -> Option<ManifestFieldError> {
        let (path, declarations) = match self {
            Self::ImportNotFound {
                import,
                location: Some(location),
                ..
            } => {
                let (path, span) = location.as_ref();
                (
                    path,
                    vec![(ManifestFieldLabel::ImportPath(import.clone()), span.clone())],
                )
            }
            Self::ConflictingImportAlias {
                alias,
                declarations: Some(bindings),
                ..
            } => {
                let (path, [earlier, later]) = bindings.as_ref();
                let labels = [later, earlier]
                    .into_iter()
                    .map(|decl| match &decl.alias {
                        Some(span) => {
                            (ManifestFieldLabel::ImportAlias(alias.clone()), span.clone())
                        }
                        None => (
                            ManifestFieldLabel::DefaultImportAlias(alias.clone()),
                            decl.path.clone(),
                        ),
                    })
                    .collect();
                (path, labels)
            }
            _ => return None,
        };
        Some(ManifestFieldError {
            error_code: INVALID_MOON_PKG_CONFIG,
            message: self.to_string(),
            path: path.clone(),
            declarations,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub struct MultipleError(pub Vec<PackageResolutionError>);

impl std::fmt::Display for MultipleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, err) in self.0.iter().enumerate() {
            writeln!(f, "Error {}: {}", i + 1, err)?;
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct ImportLoop(pub Vec<PackageFQN>);

impl std::fmt::Display for ImportLoop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, pkg) in self.0.iter().enumerate() {
            if i > 0 {
                write!(f, " -> ")?;
            }
            write!(f, "{}", pkg)?;
        }
        Ok(())
    }
}
