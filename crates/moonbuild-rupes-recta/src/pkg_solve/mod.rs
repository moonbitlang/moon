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

//! This module solves the dependency relationship between packages.

mod model;
mod solve;
mod verify;

use crate::{discover::DiscoverResult, pkg_solve::verify::verify_and_compute_support};
use log::info;
use moonutil::{
    diagnostic::ManifestWarning, resolution::ModuleDependencyGraph, target::TargetBackend,
    user_log::UserLog,
};
use tracing::{Level, instrument};

pub use model::{DepEdge, PackageRelations, PackageResolutionError};
use solve::solve_only;

/// Resolve package imports and virtual-package references, validate their
/// relationships, and check dependency support for the selected backend.
#[instrument(level = Level::DEBUG, skip_all)]
pub fn resolve_packages(
    modules: &ModuleDependencyGraph,
    packages: &DiscoverResult,
    enable_coverage: bool,
    backend: TargetBackend,
    user_log: &UserLog,
    warnings: &mut Vec<ManifestWarning>,
) -> Result<PackageRelations, PackageResolutionError> {
    info!("Starting dependency resolution");

    let mut res = solve_only(modules, packages, enable_coverage, backend, warnings)?;
    res.unsupported_targets = verify_and_compute_support(
        &res,
        packages,
        modules.input_module_ids(),
        backend,
        user_log,
    )?;

    info!("Dependency resolution completed successfully");
    Ok(res)
}
