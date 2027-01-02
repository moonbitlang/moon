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

//! User intent, a small shim from command semantics to requested artifacts.
//!
//! A user intent may map to zero or more logical results based on the resolved
//! package. Build planning, rather than the CLI adapter, selects the actions
//! that provide those results for the current backend.

use moonutil::{resolution::ModuleId, target::TargetBackend};

use crate::{
    build_plan::{ArtifactKey, InputDirective},
    cond_comp::get_file_target_backend,
    discover::DiscoveredPackage,
    model::{BackendConfig, BuildTarget, PackageId, TargetKind},
    pkg_solve::PackageRelations,
    resolve::{ResolvedProject, UnresolvedBackend},
};

/// A concise set of user actions that expand into requested artifact groups.
#[derive(Clone, Copy, Debug)]
pub enum UserIntent {
    /// Build a package (produce either .core or an executable).
    Build(PackageId),
    /// Run a package (executable of Source target). Does not actually execute the output.
    Run(PackageId),
    /// Check a package (source/whitebox/blackbox).
    Check(PackageId),
    /// Prove a package (source only).
    Prove(PackageId),
    /// Build the driver and executable for a selected test target.
    Test(BuildTarget),
    /// List a target's tests without building the executable.
    TestOutline(BuildTarget),
    /// Bench a target (same artifacts as Test, different runtime behavior).
    Bench(BuildTarget),
    /// Build per-package artifacts for module packaging.
    Bundle {
        module: ModuleId,
        /// Bundle release Wasm library objects alongside the Core IR.
        wasm_objects: bool,
    },
    /// Build docs for a single module.
    Doc(ModuleId),
    /// Generate .mbti for a package (non-virtual only).
    Info(PackageId),
}

impl UserIntent {
    fn append_program(
        self,
        out: &mut Vec<ArtifactKey>,
        backend: &BackendConfig,
        target: BuildTarget,
    ) {
        if matches!(backend, BackendConfig::Wasm { use_wat: true, .. }) {
            out.push(ArtifactKey::WasmText {
                package: target.package,
                target_kind: target.kind,
            });
            // Build reports the requested WAT. Run, test and bench also need
            // the executable as a requested result for their runtime.
            if matches!(self, Self::Build(_)) {
                return;
            }
        }
        out.push(ArtifactKey::Executable {
            package: target.package,
            target_kind: target.kind,
        });
    }

    /// Append the logical artifacts represented by this intent to `out`.
    ///
    /// Backend-incompatible test targets are appended to `skipped_tests` so the
    /// caller can explain their omission. Neither collection is deduplicated.
    pub fn append_artifacts(
        self,
        resolved: &ResolvedProject,
        out: &mut Vec<ArtifactKey>,
        skipped_tests: &mut Vec<BuildTarget>,
        directive: &InputDirective,
        backend: &BackendConfig,
    ) -> Result<(), UnresolvedBackend> {
        let target_backend = backend.target_backend();
        let relations = resolved.relations_for(target_backend)?;
        match self {
            UserIntent::Build(pkg) => {
                let pkg_info = resolved.pkg_dirs.get_package(pkg);
                if !pkg_info.has_implementation() {
                    // Pure virtual package: compile its interface instead of building code
                    out.push(ArtifactKey::VirtualContractMi { package: pkg });
                } else {
                    // FIXME: Wasm and JS still request `Executable` for a
                    // foreign library. Request `ForeignLibrary` on every
                    // backend so a foreign library has one
                    // artifact identity on all backends.
                    if is_foreign_library(pkg_info) && target_backend.is_native() {
                        // Native and LLVM hosts link a foreign library as a
                        // static archive instead of running an executable.
                        out.push(ArtifactKey::ForeignLibrary { package: pkg });
                    } else if is_linkable(pkg_info, target_backend) {
                        self.append_program(out, backend, pkg.build_target(TargetKind::Source));
                    } else {
                        out.push(ArtifactKey::CoreIr {
                            package: pkg,
                            target_kind: TargetKind::Source,
                        });
                    }
                }
            }
            UserIntent::Run(pkg) => {
                let pkg_info = resolved.pkg_dirs.get_package(pkg);
                if !pkg_info.has_implementation() {
                    // Pure virtual package: we can't do anything
                } else {
                    self.append_program(out, backend, pkg.build_target(TargetKind::Source));
                }
            }
            UserIntent::Check(pkg) => {
                let pkg_info = resolved.pkg_dirs.get_package(pkg);
                if pkg_info.has_implementation() {
                    // - Always check Source.
                    // - If this package is not a virtual implementation, we can
                    //   check tests (virtual impls cannot be tested).
                    // - When checking tests, always check blackbox tests, and
                    //   only check whitebox if it has related files.
                    out.push(ArtifactKey::CheckMi {
                        package: pkg,
                        target_kind: TargetKind::Source,
                    });
                    if !pkg_info.is_virtual_impl()
                        && resolved.local_modules().contains(&pkg_info.module)
                    {
                        // If the package is in a local module, we check its
                        // blackbox/whitebox tests otherwise we skip checking
                        // its blackbox/whitebox tests

                        if has_whitebox_decl(resolved, pkg, directive) {
                            let whitebox_target = pkg.build_target(TargetKind::WhiteboxTest);
                            if !should_skip_test_target(
                                resolved,
                                relations,
                                whitebox_target,
                                target_backend,
                                skipped_tests,
                            ) {
                                out.push(ArtifactKey::CheckMi {
                                    package: pkg,
                                    target_kind: TargetKind::WhiteboxTest,
                                });
                            }
                        }
                        let blackbox_target = pkg.build_target(TargetKind::BlackboxTest);
                        if !should_skip_test_target(
                            resolved,
                            relations,
                            blackbox_target,
                            target_backend,
                            skipped_tests,
                        ) {
                            out.push(ArtifactKey::CheckMi {
                                package: pkg,
                                target_kind: TargetKind::BlackboxTest,
                            });
                        }
                    }
                } else {
                    // Pure virtual package: compile its interface
                    out.push(ArtifactKey::VirtualContractMi { package: pkg });
                }
            }
            UserIntent::Prove(pkg) => {
                out.push(ArtifactKey::ProofWhyml {
                    package: pkg,
                    target_kind: TargetKind::Source,
                });
            }
            UserIntent::Test(target)
            | UserIntent::TestOutline(target)
            | UserIntent::Bench(target) => {
                let BuildTarget { package, kind } = target;
                debug_assert!(kind.is_test());
                let pkg_info = resolved.pkg_dirs.get_package(package);
                if !pkg_info.has_implementation() || pkg_info.is_virtual_impl() {
                    return Ok(());
                }
                if kind == TargetKind::WhiteboxTest
                    && !has_whitebox_decl(resolved, package, directive)
                {
                    return Ok(());
                }

                if should_skip_test_target(
                    resolved,
                    relations,
                    target,
                    target_backend,
                    skipped_tests,
                ) {
                    return Ok(());
                }
                if !matches!(self, UserIntent::TestOutline(_)) {
                    self.append_program(out, backend, target);
                    out.push(ArtifactKey::GeneratedTestDriver {
                        package,
                        target_kind: kind,
                    });
                    if target_backend == TargetBackend::Js {
                        out.push(ArtifactKey::NodeTestPackageConfig { package });
                    }
                }
                out.push(ArtifactKey::GeneratedTestMetadata {
                    package,
                    target_kind: kind,
                });
            }
            UserIntent::Bundle {
                module,
                wasm_objects,
            } => {
                // Request each package directly, including orphan packages. The
                // build graph orders dependencies; no aggregate core is needed.
                let packages = resolved
                    .pkg_dirs
                    .packages_for_module(module)
                    .expect("bundle module should exist");
                // TODO(bundle-virtual): Request the contract as a bundle root
                // when the stdlib gains a pure virtual package, and cover its
                // installed interface in a bundle fixture.
                for &package in packages.values() {
                    let pkg = resolved.pkg_dirs.get_package(package);
                    if !pkg.effective_supported_targets.contains(&target_backend)
                        || !pkg.has_implementation()
                    {
                        continue;
                    }
                    out.push(ArtifactKey::CoreIr {
                        package,
                        target_kind: TargetKind::Source,
                    });
                    if wasm_objects
                        && target_backend == TargetBackend::Wasm
                        && crate::special_cases::bundles_wasm_object(pkg)
                    {
                        out.push(ArtifactKey::WasmLibraryObject { package });
                    }
                }
            }
            UserIntent::Doc(module_id) => {
                out.push(ArtifactKey::DocsDir { module: module_id });
            }
            UserIntent::Info(pkg) => {
                let pkg_info = resolved.pkg_dirs.get_package(pkg);
                if !(pkg_info.is_virtual_impl() || pkg_info.is_virtual()) {
                    out.push(ArtifactKey::GeneratedMbti {
                        package: pkg,
                        target_kind: TargetKind::Source,
                    });
                }
                // else: skip virtual packages to mirror `moon info` behavior
            }
        }
        Ok(())
    }
}

/// Whether the package is declared with `pkgtype(kind: "foreign_library")`,
/// or the legacy `link: true`, without also being a main package.
#[inline]
fn is_foreign_library(pkg: &DiscoveredPackage) -> bool {
    pkg.raw.force_link && !pkg.raw.is_main
}

#[inline]
fn is_linkable(pkg: &DiscoveredPackage, target_backend: TargetBackend) -> bool {
    pkg.raw.force_link
        || pkg
            .raw
            .link
            .as_ref()
            .is_some_and(|link| link.need_link(target_backend))
        || pkg.raw.is_main
}

/// Determine if any *_wbtest.mbt files are declared by the package.
fn has_whitebox_decl(
    resolved: &ResolvedProject,
    pkg_id: PackageId,
    directive: &InputDirective,
) -> bool {
    // If the user explicitly specified a patch file for whitebox tests, we consider
    // that as an indication that whitebox tests are desired.
    if let Some((target, _)) = &directive.specify_patch_file
        && target == &pkg_id.build_target(TargetKind::WhiteboxTest)
    {
        return true;
    }

    // Otherwise, check the source files for any whitebox test declarations.
    let pkg = resolved.pkg_dirs.get_package(pkg_id);
    pkg.source_files.iter().any(|p| {
        let file_stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let (_, with_target_stripped) = get_file_target_backend(file_stem);
        with_target_stripped.ends_with("_wbtest")
    })
}

fn should_skip_test_target(
    resolved: &ResolvedProject,
    relations: &PackageRelations,
    target: BuildTarget,
    target_backend: TargetBackend,
    skipped_tests: &mut Vec<BuildTarget>,
) -> bool {
    // Only test-specific imports can make a test skippable. If the source
    // itself is incompatible, preserve the ordinary backend diagnostic.
    if !matches!(
        target.kind,
        TargetKind::WhiteboxTest | TargetKind::BlackboxTest
    ) || target_supports_backend(resolved, relations, target, target_backend)
        || !target_supports_backend(
            resolved,
            relations,
            target.package.build_target(TargetKind::Source),
            target_backend,
        )
    {
        return false;
    }

    skipped_tests.push(target);
    true
}

fn target_supports_backend(
    resolved: &ResolvedProject,
    relations: &PackageRelations,
    target: BuildTarget,
    target_backend: TargetBackend,
) -> bool {
    // Targets without edges may be absent from the graph, so check the package
    // declaration as well as the propagated incompatibilities.
    resolved
        .pkg_dirs
        .get_package(target.package)
        .effective_supported_targets
        .contains(&target_backend)
        && !relations.unsupported_targets.contains(&target)
}
