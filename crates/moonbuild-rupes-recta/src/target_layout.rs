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

//! Target directory layout and build artifact path resolution.
//!
//! [`TargetLayout`] owns paths under the selected target directory. It does not
//! know about installed toolchain artifacts. [`ArtifactPathResolver`] composes a
//! target layout with optional stdlib/toolchain artifacts for callers that need
//! to resolve logical build artifacts to physical paths.

use std::{
    ffi::{OsStr, OsString},
    fmt::Display,
    path::{Path, PathBuf},
};

use crate::RunMode;
use moonutil::{resolution::ModuleSource, target::TargetBackend};

use crate::{
    ResolvedProject,
    build_plan::{ArtifactKey, BuildAction},
    discover::{DiscoverResult, DiscoveredPackage},
    model::{BuildTarget, OperatingSystem, PackageId, TargetKind},
    pkg_name::PackageFQN,
};

/// The extension of the intermediate representation emitted by the Build action.
const CORE_EXTENSION: &str = ".core";
/// The extension of the package public interface file emitted by Check and Build.
const MI_EXTENSION: &str = ".mi";
/// Implementation packages generate a dummy mi file so they are not rebuilt every time.
const IMPL_MI_EXTENSION: &str = ".impl.mi";
pub const GENERATED_TEST_DRIVER_PREFIX: &str = "__generated_driver_for";
const PACKAGES_JSON: &str = "packages.json";
const PACKAGES_INDEX_JSON: &str = "index.json";

#[derive(Clone, Copy, Debug)]
pub enum ExecutableArtifact {
    Wasm,
    WasmGC { use_wat: bool },
    Js,
    NativeExecutable,
    LlvmExecutable,
}

#[derive(Clone, Copy, Debug)]
pub enum LinkedCoreArtifact {
    Wasm,
    WasmGC { use_wat: bool },
    Js,
    NativeC { compressed: bool },
    NativeObject,
    LlvmObject,
}

impl LinkedCoreArtifact {
    fn target_backend(self) -> TargetBackend {
        match self {
            Self::Wasm => TargetBackend::Wasm,
            Self::WasmGC { .. } => TargetBackend::WasmGC,
            Self::Js => TargetBackend::Js,
            Self::NativeC { .. } | Self::NativeObject => TargetBackend::Native,
            Self::LlvmObject => TargetBackend::LLVM,
        }
    }

    fn extension(self, os: OperatingSystem) -> &'static str {
        match self {
            Self::WasmGC { use_wat: true } => ".wat",
            Self::Wasm | Self::WasmGC { .. } => ".wasm",
            Self::Js => ".js",
            Self::NativeC { compressed: true } => ".c.zst",
            Self::NativeC { compressed: false } => ".c",
            Self::NativeObject | Self::LlvmObject => object_file_ext(os),
        }
    }
}

impl ExecutableArtifact {
    fn target_backend(self) -> TargetBackend {
        match self {
            Self::Wasm => TargetBackend::Wasm,
            Self::WasmGC { .. } => TargetBackend::WasmGC,
            Self::Js => TargetBackend::Js,
            Self::NativeExecutable => TargetBackend::Native,
            Self::LlvmExecutable => TargetBackend::LLVM,
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::WasmGC { use_wat: true } => ".wat",
            Self::Wasm | Self::WasmGC { .. } => ".wasm",
            Self::Js => ".js",
            Self::NativeExecutable | Self::LlvmExecutable => ".exe",
        }
    }
}

/// Whether target artifacts use the single-module compatibility layout or the
/// module-qualified workspace layout.
#[derive(Clone, Debug)]
pub enum TargetLayoutMode {
    /// Flatten packages from the selected module and place dependencies under `.mooncakes`.
    Mono { main_module: ModuleSource },
    /// Qualify every package by module name.
    Workspace,
}

impl TargetLayoutMode {
    pub fn from_resolved_project(resolved_project: &ResolvedProject) -> Self {
        match resolved_project.local_modules() {
            &[module_id] => Self::Mono {
                main_module: resolved_project
                    .module_graph
                    .module_source(module_id)
                    .clone(),
            },
            _ => Self::Workspace,
        }
    }

    fn package_dir(&self, mut dir: PathBuf, pkg: &PackageFQN) -> PathBuf {
        match self {
            TargetLayoutMode::Mono { main_module } if pkg.module() == main_module => {
                // no nested directory for the working module
            }
            TargetLayoutMode::Mono { .. } => {
                dir.push(moonutil::constants::DEP_PATH);
                dir.extend(pkg.module().name().segments());
            }
            TargetLayoutMode::Workspace => {
                dir.extend(pkg.module().name().segments());
            }
        }
        dir.extend(pkg.package().segments());

        dir
    }
}

/// Formatting has no build configuration. Keep its historical output directory
/// without making it participate in backend/profile selection.
pub struct FormatLayout {
    root: PathBuf,
    mode: TargetLayoutMode,
}

impl FormatLayout {
    pub fn new(target_dir: &Path, mode: TargetLayoutMode) -> Self {
        Self {
            root: target_dir.join("wasm-gc/release/format"),
            mode,
        }
    }

    pub fn format_artifact_path(&self, pkg: &PackageFQN, filename: &OsStr) -> PathBuf {
        self.mode.package_dir(self.root.clone(), pkg).join(filename)
    }

    pub fn format_root_artifact_path(&self, filename: &OsStr) -> PathBuf {
        self.root.join(filename)
    }
}

/// Target folder layout for generated artifacts.
#[derive(Clone, Debug)]
pub struct TargetLayout {
    // Production callers prepare this root through moonutil's project directory
    // resolution. Preserve its Windows verbatim prefix throughout path assembly;
    // output paths cannot be filesystem-canonicalized before they are produced.
    /// The base target directory, usually `<project-root>/_build` or
    /// `<source-dir>/_build/<file-name>` for a standalone file.
    target_base_dir: PathBuf,
    mode: TargetLayoutMode,
    /// Semantic selection shared with resolution and planning.
    configuration: crate::BuildConfiguration,
    /// The operation done.
    run_mode: RunMode,
}

impl TargetLayout {
    pub fn new(
        target_base_dir: PathBuf,
        mode: TargetLayoutMode,
        configuration: crate::BuildConfiguration,
        run_mode: RunMode,
    ) -> Self {
        Self {
            target_base_dir,
            mode,
            configuration,
            run_mode,
        }
    }

    pub fn from_resolved_project(
        target_base_dir: PathBuf,
        resolved_project: &ResolvedProject,
        configuration: crate::BuildConfiguration,
        run_mode: RunMode,
    ) -> Self {
        Self::new(
            target_base_dir,
            TargetLayoutMode::from_resolved_project(resolved_project),
            configuration,
            run_mode,
        )
    }

    pub fn configuration(&self) -> crate::BuildConfiguration {
        self.configuration
    }

    pub(crate) fn run_mode(&self) -> RunMode {
        self.run_mode
    }

    pub fn target_base_dir(&self) -> &Path {
        &self.target_base_dir
    }

    /// Returns the directory the given package resides in.
    ///
    /// In the mono compatibility layout, packages from the selected main module
    /// are flattened to `_build/<backend>[/<opt_level>/build]/<...package>/`
    /// and all others go under
    /// `_build/<backend>[/<opt_level>/build]/.mooncakes/<...module>/<...package>`.
    ///
    /// In the workspace layout, all packages go under
    /// `_build/<backend>[/<opt_level>/build]/<...module>/<...package>`.
    pub fn package_dir(&self, pkg: &PackageFQN) -> PathBuf {
        self.mode.package_dir(self.artifact_root(), pkg)
    }

    /// Artifact root for the selected backend, profile, and run mode.
    pub fn artifact_root(&self) -> PathBuf {
        // FIXME: Distinguish targets within one Windows predicate when the
        // configuration also identifies architecture and ABI.
        let backend_dir = match self.configuration.windows_cfg_override() {
            Some(true) => "native-windows",
            Some(false) => "native-unix",
            None => self.configuration.backend.to_dir_name(),
        };
        self.target_base_dir
            .join(backend_dir)
            .join(self.configuration.profile.as_str())
            .join(self.run_mode.to_dir_name())
    }

    pub fn core_of_build_target(&self, pkg_list: &DiscoverResult, target: &BuildTarget) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(target.package).fqn;
        let mut base_dir = self.package_dir(pkg_fqn);
        base_dir.push(format!(
            "{}{}",
            artifact(pkg_fqn, target.kind),
            CORE_EXTENSION
        ));
        base_dir
    }

    pub fn mi_of_build_target(&self, pkg_list: &DiscoverResult, target: &BuildTarget) -> PathBuf {
        self.mi_of_build_target_aux(pkg_list, target, false)
    }

    pub fn mi_of_build_target_impl_virtual(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
    ) -> PathBuf {
        self.mi_of_build_target_aux(pkg_list, target, true)
    }

    fn mi_of_build_target_aux(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
        is_implementing_virtual: bool,
    ) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(target.package).fqn;
        let mut base_dir = self.package_dir(pkg_fqn);
        base_dir.push(format!(
            "{}{}",
            artifact(pkg_fqn, target.kind),
            if is_implementing_virtual {
                IMPL_MI_EXTENSION
            } else {
                MI_EXTENSION
            }
        ));
        base_dir
    }

    /// For each backend/opt_level/run_mode, there's a copy of all_pkgs.json.
    pub fn all_pkgs_of_build_target(&self) -> PathBuf {
        let mut dir = self.artifact_root();
        dir.push(crate::all_pkgs::ALL_PKGS_JSON);
        dir
    }

    pub fn linked_core_of_build_target(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
        linked_core: LinkedCoreArtifact,
    ) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(target.package).fqn;
        assert_eq!(linked_core.target_backend(), self.configuration.backend);
        let mut base_dir = self.package_dir(pkg_fqn);
        // Keep main-package objects apart from the package's other objects.
        if matches!(linked_core, LinkedCoreArtifact::NativeObject) {
            base_dir.push(LINKED_CORE_OBJECT_DIR);
        }
        base_dir.push(format!(
            "{}{}",
            artifact(pkg_fqn, target.kind),
            linked_core.extension(self.configuration.target_os)
        ));
        base_dir
    }

    pub fn executable_of_build_target(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
        executable: ExecutableArtifact,
    ) -> PathBuf {
        assert_eq!(executable.target_backend(), self.configuration.backend);
        let pkg_fqn = &pkg_list.get_package(target.package).fqn;
        let mut base_dir = self.package_dir(pkg_fqn);
        base_dir.push(format!(
            "{}{}",
            artifact(pkg_fqn, target.kind),
            executable.extension(),
        ));
        base_dir
    }

    /// Returns the object compiled from a target's generated C. The extension
    /// is `.o` on Linux and macOS, and `.obj` on Windows.
    ///
    /// Format: `_build/{backend}/{opt_level}/build/{package_path}/__moonbit_link_core__/{artifact}.{o,obj}`
    pub fn generated_c_object_of_build_target(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
    ) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(target.package).fqn;
        let mut base_dir = self.package_dir(pkg_fqn);
        base_dir.push(LINKED_CORE_OBJECT_DIR);
        base_dir.push(format!(
            "{}{}",
            artifact(pkg_fqn, target.kind),
            object_file_ext(self.configuration.target_os)
        ));
        base_dir
    }

    /// Returns the deterministic temporary `.c` path used when compiling
    /// compressed generated C with a compiler or wrapper that requires a
    /// source file path instead of reading from stdin.
    ///
    /// Format: `_build/{backend}/{opt_level}/build/{package_path}/__moonbit_link_core__/{artifact}.c`
    pub fn generated_c_temp_source_of_build_target(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
    ) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(target.package).fqn;
        let mut base_dir = self.package_dir(pkg_fqn);
        base_dir.push(LINKED_CORE_OBJECT_DIR);
        base_dir.push(format!("{}.c", artifact(pkg_fqn, target.kind)));
        base_dir
    }

    /// Returns the wasm1 object of an executable's main package under Wasm
    /// separate compilation, kept apart from the package's library object.
    ///
    /// Format: `_build/wasm/{opt_level}/build/{package_path}/__moonbit_link_core__/{artifact}.o`
    pub fn wasm_main_object_path(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
    ) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(target.package).fqn;
        let mut base_dir = self.package_dir(pkg_fqn);
        base_dir.push(LINKED_CORE_OBJECT_DIR);
        base_dir.push(format!(
            "{}{}",
            artifact(pkg_fqn, target.kind),
            WASM_OBJECT_EXTENSION
        ));
        base_dir
    }

    /// Returns the wasm1 library object of a package under Wasm separate
    /// compilation. `moonc` writes an object for a `.o` output on every host.
    ///
    /// Format: `_build/wasm/{opt_level}/build/{package_path}/{artifact}.o`
    pub fn wasm_library_object_path(
        &self,
        pkg_list: &DiscoverResult,
        package: PackageId,
    ) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(package).fqn;
        let mut base_dir = self.package_dir(pkg_fqn);
        base_dir.push(format!(
            "{}{}",
            artifact(pkg_fqn, TargetKind::Source),
            WASM_OBJECT_EXTENSION
        ));
        base_dir
    }

    /// Returns the static library a foreign-library package produces.
    ///
    /// It shares its stem with the package's executable rather than the
    /// `lib{package_name}` stem of the package's C stub archive. The extension
    /// is the target OS's static library extension: `.a` on Linux and macOS,
    /// and `.lib` on Windows.
    ///
    /// Format: `_build/{backend}/{opt_level}/build/{package_path}/{artifact}.{a,lib}`
    pub fn foreign_library_path(&self, pkg_list: &DiscoverResult, package: PackageId) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(package).fqn;
        let mut base_dir = self.package_dir(pkg_fqn);
        base_dir.push(format!(
            "{}{}",
            artifact(pkg_fqn, TargetKind::Source),
            static_library_ext(self.configuration.target_os)
        ));
        base_dir
    }

    pub fn dsym_bundle_of_build_target(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
        executable: ExecutableArtifact,
    ) -> PathBuf {
        let executable = self.executable_of_build_target(pkg_list, target, executable);
        let mut bundle = executable.into_os_string();
        bundle.push(".dSYM");
        bundle.into()
    }

    pub fn generated_test_driver(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
    ) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(target.package).fqn;
        let mut base_dir = self.package_dir(pkg_fqn);
        base_dir.push(generated_test_driver_filename(target.kind));
        base_dir
    }

    /// Maps a compiler-reported generated test driver path into this target
    /// layout. moonc reports the driver under the package's source directory.
    pub fn generated_test_driver_diagnostic_path(
        &self,
        pkg_list: &DiscoverResult,
        reported: &Path,
    ) -> Option<PathBuf> {
        let filename = reported.file_name()?;
        if !filename
            .to_string_lossy()
            .starts_with(GENERATED_TEST_DRIVER_PREFIX)
        {
            return None;
        }

        let package = pkg_list.all_packages(false).find_map(|(_, package)| {
            // Compiler paths and canonical roots may spell drive/UNC prefixes
            // differently. Containment in both directions requires the same
            // directory, without shortening paths used for I/O.
            let reported_root = reported.parent()?;
            (moonutil::path::starts_with_equivalent_prefix(reported_root, &package.root_path)
                && moonutil::path::starts_with_equivalent_prefix(&package.root_path, reported_root))
            .then_some(package)
        })?;
        Some(self.package_dir(&package.fqn).join(filename))
    }

    pub fn generated_test_driver_metadata(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
    ) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(target.package).fqn;
        let mut base_dir = self.package_dir(pkg_fqn);
        base_dir.push(format!(
            "_{}_info.json",
            build_kind_suffix_filename(target.kind)
        ));
        base_dir
    }

    pub fn runtime_output_dir(&self) -> PathBuf {
        match self.configuration.backend {
            TargetBackend::WasmGC | TargetBackend::Wasm | TargetBackend::Js => {
                panic!("Runtime output path is not applicable for non-native backends")
            }
            TargetBackend::Native | TargetBackend::LLVM => self.artifact_root(),
        }
    }

    pub fn runtime_object_path(&self, source: &Path) -> PathBuf {
        let mut result = self.runtime_output_dir();
        let stem = source
            .file_stem()
            .expect("runtime source should have a file stem")
            .to_os_string();
        let mut filename = OsString::from("runtime-");
        filename.push(stem);
        filename.push(object_file_ext(self.configuration.target_os));
        result.push(filename);
        result
    }

    pub fn runtime_archive_path(&self) -> PathBuf {
        let mut result = self.runtime_output_dir();
        result.push(format!(
            "libruntime{}",
            static_library_ext(self.configuration.target_os)
        ));
        result
    }

    pub fn generated_mbti_path(&self, pkg_list: &DiscoverResult, target: &BuildTarget) -> PathBuf {
        let pkg = &pkg_list.get_package(target.package).fqn;
        let mut base_dir = self.package_dir(pkg);
        base_dir.push(format!("{}.mbti", artifact(pkg, target.kind)));
        base_dir
    }

    pub fn verif_root(&self) -> PathBuf {
        self.target_base_dir.join("verif")
    }

    pub fn verif_package_dir(&self, pkg_list: &DiscoverResult, target: &BuildTarget) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(target.package).fqn;
        let mut dir = self.verif_root();
        // Workspace packages can share a short name, including module roots.
        if matches!(self.mode, TargetLayoutMode::Workspace) {
            dir.extend(pkg_fqn.module().name().segments());
        }
        dir.extend(pkg_fqn.package().segments());
        dir
    }

    pub fn why3_config_path(&self) -> PathBuf {
        self.verif_root().join("why3.conf")
    }

    pub fn emit_proof_whyml_path(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
    ) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(target.package).fqn;
        let mut path = self.verif_package_dir(pkg_list, target);
        path.push(format!("{}.mlw", proof_artifact_stem(pkg_fqn)));
        path
    }

    pub fn emit_proof_mi_path(&self, pkg_list: &DiscoverResult, target: &BuildTarget) -> PathBuf {
        let mut path = self.emit_proof_whyml_path(pkg_list, target);
        path.set_extension("mi");
        path
    }

    pub fn prove_whyml_path(&self, pkg_list: &DiscoverResult, target: &BuildTarget) -> PathBuf {
        self.emit_proof_whyml_path(pkg_list, target)
    }

    pub fn prove_mi_path(&self, pkg_list: &DiscoverResult, target: &BuildTarget) -> PathBuf {
        self.emit_proof_mi_path(pkg_list, target)
    }

    pub fn prove_report_path(&self, pkg_list: &DiscoverResult, target: &BuildTarget) -> PathBuf {
        let mut dir = self.verif_package_dir(pkg_list, target);
        let pkg_fqn = &pkg_list.get_package(target.package).fqn;
        dir.push(format!("{}.proof.json", artifact(pkg_fqn, target.kind)));
        dir
    }

    /// Returns the path for a C stub object file.
    ///
    /// Format: `_build/{backend}/{opt_level}/build/{package_path}/{stub_name}.{o,obj}`
    pub fn c_stub_object_path(
        &self,
        pkg_list: &DiscoverResult,
        package: PackageId,
        stub_name: &OsStr,
    ) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(package).fqn;
        let mut base_dir = self.package_dir(pkg_fqn);
        let mut stub_name = stub_name.to_os_string();
        stub_name.push(object_file_ext(self.configuration.target_os));
        base_dir.push(stub_name);
        base_dir
    }

    pub fn c_stub_library_dir(&self, pkg_list: &DiscoverResult, package: PackageId) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(package).fqn;
        self.package_dir(pkg_fqn)
    }

    /// Returns the path for a C stub static library archive.
    ///
    /// Format: `_build/{backend}/{opt_level}/build/{package_path}/lib{package_name}.{a,lib}`
    pub fn c_stub_archive_path(&self, pkg_list: &DiscoverResult, package: PackageId) -> PathBuf {
        let pkg_fqn = &pkg_list.get_package(package).fqn;
        let mut base_dir = self.package_dir(pkg_fqn);
        base_dir.push(format!(
            "lib{}{}",
            pkg_fqn.short_alias(),
            static_library_ext(self.configuration.target_os)
        ));
        base_dir
    }

    /// Returns the directory for outputting documentation.
    ///
    /// Format: `_build/doc`
    pub fn doc_dir(&self) -> PathBuf {
        let mut dir = self.target_base_dir.clone();
        dir.push("doc");
        dir
    }

    /// Returns the universal `packages.json` selector path.
    pub fn packages_selector_path(&self) -> PathBuf {
        self.target_base_dir.join(PACKAGES_JSON)
    }

    /// Returns the backend inventory path shared by package metadata consumers.
    pub fn packages_index_path(&self) -> PathBuf {
        self.target_base_dir.join(PACKAGES_INDEX_JSON)
    }

    /// Returns the package inventory for this artifact root.
    pub fn packages_json_path(&self) -> PathBuf {
        self.artifact_root().join(PACKAGES_JSON)
    }
}

#[derive(Clone, Debug)]
pub struct ArtifactPathResolver {
    target_layout: TargetLayout,
    /// Selected prebuilt artifacts. `None` also covers injected core compiled
    /// from source into the normal dependency artifact layout.
    stdlib_dir: Option<PathBuf>,
    /// A release object set is optional even for a complete Core IR bundle.
    stdlib_wasm_objects: bool,
}

impl ArtifactPathResolver {
    pub fn new(target_layout: TargetLayout, stdlib_dir: Option<PathBuf>) -> Self {
        Self {
            target_layout,
            stdlib_dir,
            stdlib_wasm_objects: false,
        }
    }

    pub fn with_stdlib_wasm_objects(mut self, enabled: bool) -> Self {
        self.stdlib_wasm_objects = enabled;
        self
    }

    pub(crate) fn stdlib_wasm_object(&self, pkg: &DiscoveredPackage) -> Option<PathBuf> {
        if !self.stdlib_wasm_objects
            || !pkg.is_stdlib
            || !crate::special_cases::bundles_wasm_object(pkg)
        {
            return None;
        }
        let (path, name) = stdlib_package_path_parts(&pkg.fqn);
        Some(moonutil::toolchain::core_package_wasm_object_in(
            self.stdlib_dir()?,
            path,
            name,
        ))
    }

    pub fn target_layout(&self) -> &TargetLayout {
        &self.target_layout
    }

    pub(crate) fn stdlib_dir(&self) -> Option<&Path> {
        self.stdlib_dir.as_deref()
    }

    /// Injected core retains its dependency identity when missing toolchain
    /// artifacts are built under the project target directory.
    pub(crate) fn uses_prebuilt_stdlib(&self, package: &DiscoveredPackage) -> bool {
        package.is_stdlib && self.stdlib_dir.is_some()
    }

    pub fn core_of_build_target(&self, pkg_list: &DiscoverResult, target: &BuildTarget) -> PathBuf {
        // Use installed `.core` files only when prebuilt stdlib is selected.
        if let Some(stdlib_dir) = self.stdlib_dir() {
            let pkg = pkg_list.get_package(target.package);
            if pkg.is_stdlib {
                assert_eq!(
                    target.kind,
                    TargetKind::Source,
                    "only the source target of injected stdlib package {} can be linked",
                    pkg.fqn
                );
                return stdlib_core_path(
                    stdlib_dir,
                    self.target_layout.configuration.backend,
                    &pkg.fqn,
                );
            }
        }

        self.target_layout.core_of_build_target(pkg_list, target)
    }

    pub fn mi_of_build_target(&self, pkg_list: &DiscoverResult, target: &BuildTarget) -> PathBuf {
        self.mi_of_build_target_aux(pkg_list, target, false)
            .into_path()
    }

    pub fn mi_of_build_target_impl_virtual(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
    ) -> MiPathResult {
        self.mi_of_build_target_aux(pkg_list, target, true)
    }

    fn mi_of_build_target_aux(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
        is_implementing_virtual: bool,
    ) -> MiPathResult {
        if let Some(prebuilt) = self.prebuilt_mi_of_build_target(pkg_list, target) {
            return prebuilt;
        }

        MiPathResult::Regular(self.target_layout.mi_of_build_target_aux(
            pkg_list,
            target,
            is_implementing_virtual,
        ))
    }

    pub(crate) fn metadata_mi_of_build_target(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
        is_implementing_virtual: bool,
    ) -> MiPathResult {
        if let Some(prebuilt) = self.prebuilt_mi_of_build_target(pkg_list, target) {
            return prebuilt;
        }

        let path = if self.target_layout.run_mode == RunMode::Prove
            && !pkg_list.is_stdlib_package(target.package)
        {
            self.target_layout.emit_proof_mi_path(pkg_list, target)
        } else {
            self.target_layout
                .mi_of_build_target_aux(pkg_list, target, is_implementing_virtual)
        };
        MiPathResult::Regular(path)
    }

    fn prebuilt_mi_of_build_target(
        &self,
        pkg_list: &DiscoverResult,
        target: &BuildTarget,
    ) -> Option<MiPathResult> {
        // Stdlib packages use their installed contract `.mi` when stdlib is
        // injected. An implementation check still reads that contract via
        // `-check-mi`; its `.impl.mi` is a local check output, never an
        // installed stdlib artifact.
        if let Some(stdlib_dir) = self.stdlib_dir() {
            let pkg = pkg_list.get_package(target.package);
            if pkg.is_stdlib {
                return Some(MiPathResult::Std(stdlib_mi_path(
                    stdlib_dir,
                    self.target_layout.configuration.backend,
                    &pkg.fqn,
                )));
            }
        }

        None
    }

    pub(crate) fn paths_for_artifact(
        &self,
        key: &ArtifactKey,
        action_context: BuildAction<'_>,
        packages: &DiscoverResult,
        options: ArtifactPathOptions,
    ) -> Vec<PathBuf> {
        match key {
            ArtifactKey::CheckMi {
                package,
                target_kind,
            }
            | ArtifactKey::BuildMi {
                package,
                target_kind,
            } => self.package_interface_paths(
                action_context,
                package.build_target(*target_kind),
                packages,
            ),
            ArtifactKey::CoreIr {
                package,
                target_kind,
            } => vec![self.core_of_build_target(packages, &package.build_target(*target_kind))],
            ArtifactKey::VirtualContractMi { package } => {
                let target = package.build_target(TargetKind::Source);
                vec![self.mi_of_build_target(packages, &target)]
            }
            ArtifactKey::ProofMi {
                package,
                target_kind,
            } => vec![
                self.target_layout
                    .emit_proof_mi_path(packages, &package.build_target(*target_kind)),
            ],
            ArtifactKey::ProofWhyml {
                package,
                target_kind,
            } => vec![
                self.target_layout
                    .emit_proof_whyml_path(packages, &package.build_target(*target_kind)),
            ],
            ArtifactKey::CStubObject { package, source } => vec![
                self.target_layout.c_stub_object_path(
                    packages,
                    *package,
                    source
                        .file_stem()
                        .expect("C stub declaration should have a file name"),
                ),
            ],
            ArtifactKey::CStubLibrary { package } => {
                vec![self.target_layout.c_stub_archive_path(packages, *package)]
            }
            ArtifactKey::LinkedCore {
                package,
                target_kind,
            } => {
                let target = package.build_target(*target_kind);
                vec![self.target_layout.linked_core_of_build_target(
                    packages,
                    &target,
                    options.linked_core,
                )]
            }
            ArtifactKey::LinkedWasm {
                package,
                target_kind,
            } => {
                let fqn = &packages.get_package(*package).fqn;
                // A visible intermediate could collide with a child package directory.
                vec![
                    self.target_layout
                        .package_dir(fqn)
                        .join(format!(".{}.unoptimized.wasm", artifact(fqn, *target_kind))),
                ]
            }
            ArtifactKey::WasmText {
                package,
                target_kind,
            } => vec![
                self.target_layout
                    .executable_of_build_target(
                        packages,
                        &package.build_target(*target_kind),
                        ExecutableArtifact::Wasm,
                    )
                    .with_extension("wat"),
            ],
            ArtifactKey::WasmMainObject {
                package,
                target_kind,
            } => vec![
                self.target_layout
                    .wasm_main_object_path(packages, &package.build_target(*target_kind)),
            ],
            ArtifactKey::WasmLibraryObject { package } => {
                vec![
                    self.target_layout
                        .wasm_library_object_path(packages, *package),
                ]
            }
            ArtifactKey::GeneratedCObject {
                package,
                target_kind,
            } => {
                vec![self.target_layout.generated_c_object_of_build_target(
                    packages,
                    &package.build_target(*target_kind),
                )]
            }
            ArtifactKey::Executable {
                package,
                target_kind,
            } => {
                let target = package.build_target(*target_kind);
                vec![self.target_layout.executable_of_build_target(
                    packages,
                    &target,
                    options.executable,
                )]
            }
            ArtifactKey::ForeignLibrary { package } => {
                vec![self.target_layout.foreign_library_path(packages, *package)]
            }
            ArtifactKey::GeneratedTestDriver {
                package,
                target_kind,
            } => {
                let target = package.build_target(*target_kind);
                vec![self.target_layout.generated_test_driver(packages, &target)]
            }
            ArtifactKey::GeneratedTestMetadata {
                package,
                target_kind,
            } => {
                let target = package.build_target(*target_kind);
                vec![
                    self.target_layout
                        .generated_test_driver_metadata(packages, &target),
                ]
            }
            ArtifactKey::NodeTestPackageConfig { package } => {
                let pkg = &packages.get_package(*package).fqn;
                vec![self.target_layout.package_dir(pkg).join("package.json")]
            }
            ArtifactKey::RuntimeObject { .. } => {
                let BuildAction::BuildRuntimeObject { index, info } = action_context else {
                    unreachable!("runtime object artifacts require runtime object actions")
                };
                vec![
                    self.target_layout
                        .runtime_object_path(&info.source_files[index as usize]),
                ]
            }
            ArtifactKey::RuntimeLibrary => {
                vec![self.target_layout.runtime_archive_path()]
            }
            ArtifactKey::GeneratedMbti {
                package,
                target_kind,
            } => {
                let target = package.build_target(*target_kind);
                vec![self.target_layout.generated_mbti_path(packages, &target)]
            }
            ArtifactKey::DocsDir { .. } => vec![self.target_layout.doc_dir()],
        }
    }

    fn package_interface_paths(
        &self,
        action_context: BuildAction<'_>,
        target: BuildTarget,
        packages: &DiscoverResult,
    ) -> Vec<PathBuf> {
        match action_context {
            BuildAction::Check { info, .. } if info.check_mi_against.is_some() => {
                // Generate a `.mi` artifact in edge cases such as --no-mi and
                // virtual implementation checks.
                match self.mi_of_build_target_impl_virtual(packages, &target) {
                    MiPathResult::Regular(p) => vec![p],
                    MiPathResult::Std(_) => unreachable!(
                        "checks of injected stdlib implementations must not be planned as providers"
                    ),
                }
            }
            BuildAction::Check { .. } | BuildAction::BuildCore { .. } => {
                vec![self.mi_of_build_target(packages, &target)]
            }
            _ => panic!("package interface action context should be Check or BuildCore"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ArtifactPathOptions {
    pub executable: ExecutableArtifact,
    pub linked_core: LinkedCoreArtifact,
}

pub enum MiPathResult {
    Regular(PathBuf),
    Std(PathBuf),
}

impl MiPathResult {
    pub fn into_path(self) -> PathBuf {
        match self {
            MiPathResult::Regular(p) => p,
            MiPathResult::Std(p) => p,
        }
    }
}

/// A common structure for generating artifact basenames of packages.
///
/// We need to disambiguate between different kinds of output, so each artifact
/// will have a different suffix.
///
/// Note that this is different from [`crate::build_lower::compiler::CompiledPackageName`],
/// which represents the full package name passed to the compiler.
#[derive(Clone, Debug)]
struct PackageArtifactName<'a> {
    pub fqn: &'a PackageFQN,
    pub kind: TargetKind,
}

/// The package-relative directory holding object-form linked Core payloads.
const LINKED_CORE_OBJECT_DIR: &str = "__moonbit_link_core__";
const WASM_OBJECT_EXTENSION: &str = ".o";

fn artifact(fqn: &'_ PackageFQN, kind: TargetKind) -> PackageArtifactName<'_> {
    PackageArtifactName { fqn, kind }
}

fn encode_proof_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        match byte {
            b'a'..=b'z' | b'0'..=b'9' => out.push(byte as char),
            b'_' => out.push_str("_u"),
            _ => out.push_str(&format!("_x{byte:02x}")),
        }
    }
    out
}

pub(crate) fn proof_artifact_stem(fqn: &PackageFQN) -> String {
    let mut stem = String::from("pkg");
    for segment in fqn.segments() {
        let encoded = encode_proof_segment(segment);
        stem.push('_');
        stem.push_str(&encoded.len().to_string());
        stem.push('_');
        stem.push_str(&encoded);
    }
    stem
}

impl Display for PackageArtifactName<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}{}",
            self.fqn.short_alias(),
            build_kind_suffix(self.kind)
        )
    }
}

fn build_kind_suffix(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Source => "",
        TargetKind::WhiteboxTest => ".whitebox_test",
        TargetKind::BlackboxTest => ".blackbox_test",
        TargetKind::InlineTest => ".internal_test",
        TargetKind::SubPackage => "_sub",
    }
}

fn build_kind_suffix_filename(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Source => "",
        TargetKind::WhiteboxTest => "_whitebox_test",
        TargetKind::BlackboxTest => "_blackbox_test",
        TargetKind::InlineTest => "_internal_test",
        TargetKind::SubPackage => "_sub",
    }
}

fn generated_test_driver_filename(kind: TargetKind) -> String {
    format!(
        "{GENERATED_TEST_DRIVER_PREFIX}{}.mbt",
        build_kind_suffix_filename(kind)
    )
}

/// Returns the file extension for static libraries on the given OS.
fn static_library_ext(os: OperatingSystem) -> &'static str {
    match os {
        OperatingSystem::Windows => ".lib",
        OperatingSystem::Linux | OperatingSystem::MacOS => ".a",
        OperatingSystem::None => panic!("No static library extension for no-OS targets"),
    }
}

/// Returns the file extension for object files on the given OS.
fn object_file_ext(os: OperatingSystem) -> &'static str {
    match os {
        OperatingSystem::Windows => ".obj",
        OperatingSystem::Linux | OperatingSystem::MacOS => ".o",
        OperatingSystem::None => panic!("No object file extension for no-OS targets"),
    }
}

pub fn stdlib_mi_path(core_root: &Path, backend: TargetBackend, fqn: &PackageFQN) -> PathBuf {
    let (package_name, package_last_segment) = stdlib_package_path_parts(fqn);
    moonutil::toolchain::core_package_mi_in(core_root, backend, package_name, package_last_segment)
}

pub fn stdlib_core_path(core_root: &Path, backend: TargetBackend, fqn: &PackageFQN) -> PathBuf {
    let (package_name, package_last_segment) = stdlib_package_path_parts(fqn);
    moonutil::toolchain::core_package_core_in(
        core_root,
        backend,
        package_name,
        package_last_segment,
    )
}

fn stdlib_package_path_parts(fqn: &PackageFQN) -> (&str, &str) {
    let package_last_segment = fqn
        .package()
        .segments()
        .next_back()
        .expect("Package must have at least one segment");
    (fqn.package().as_str(), package_last_segment)
}

#[cfg(test)]
mod tests {
    use moonutil::cond_expr::OptLevel;
    use std::path::PathBuf;

    use indexmap::IndexSet;
    use moonutil::{
        compiler_flags::{ARKind, CC, CCKind, NativeAllocator, Toolchain},
        manifest::MoonMod,
        package::{MoonPkg, MoonPkgFormatter, SupportedTargetsDeclKind},
        resolution::{ModuleDependencyGraph, ModuleSource},
    };

    use super::*;
    use crate::{
        build_plan::{
            ArtifactKey, BuildAction, BuildCStubsInfo, BuildRuntimeInfo, BuildTargetInfo,
        },
        discover::DiscoveredPackage,
        pkg_name::{PackageFQN, PackagePath},
    };

    fn module(name: &str) -> ModuleSource {
        ModuleSource::from_local_module(
            &MoonMod {
                name: name.to_owned(),
                ..Default::default()
            },
            &PathBuf::from(format!("/tmp/{name}")),
        )
        .expect("test module should have a valid version")
    }

    fn layout(backend: TargetBackend, mode: TargetLayoutMode) -> TargetLayout {
        TargetLayout::new(
            PathBuf::from("_build"),
            mode,
            crate::BuildConfiguration::new(backend, OptLevel::Debug),
            RunMode::Build,
        )
    }

    fn artifact_options(executable: ExecutableArtifact) -> ArtifactPathOptions {
        let linked_core = match executable {
            ExecutableArtifact::Wasm => LinkedCoreArtifact::Wasm,
            ExecutableArtifact::WasmGC { use_wat } => LinkedCoreArtifact::WasmGC { use_wat },
            ExecutableArtifact::Js => LinkedCoreArtifact::Js,
            ExecutableArtifact::NativeExecutable => {
                LinkedCoreArtifact::NativeC { compressed: false }
            }
            ExecutableArtifact::LlvmExecutable => LinkedCoreArtifact::LlvmObject,
        };
        ArtifactPathOptions {
            executable,
            linked_core,
        }
    }

    fn supported_targets() -> IndexSet<TargetBackend> {
        TargetBackend::all().iter().copied().collect()
    }

    fn moon_pkg(supported_targets: IndexSet<TargetBackend>) -> MoonPkg {
        MoonPkg {
            experimental: false,
            allow_experimental_packages: None,
            is_main: false,
            force_link: false,
            sub_package: None,
            imports: Vec::new(),
            wbtest_imports: Vec::new(),
            test_imports: Vec::new(),
            formatter: MoonPkgFormatter {
                ignore: Default::default(),
            },
            link: None,
            warn_list: None,
            proof_enabled: false,
            targets: None,
            pre_build: None,
            supported_targets,
            native_stub: None,
            virtual_pkg: None,
            implement: None,
            overrides: None,
            max_concurrent_tests: None,
            regex_backend: None,
            local_rules: None,
        }
    }

    fn moon_mod(name: &str) -> MoonMod {
        MoonMod {
            name: name.to_string(),
            version: None,
            private: None,
            deps: Default::default(),
            readme: None,
            repository: None,
            license: None,
            keywords: None,
            description: None,
            compile_flags: None,
            link_flags: None,
            source: None,
            rule: None,
            ext: Default::default(),
            warn_list: None,
            preferred_target: None,
            supported_targets: None,
            scripts: None,
            __moonbit_unstable_prebuild: None,
        }
    }

    fn build_target_info() -> BuildTargetInfo {
        BuildTargetInfo {
            regular_files: Vec::new(),
            mbtp_files: Vec::new(),
            whitebox_files: Vec::new(),
            doctest_files: Vec::new(),
            warn_list: None,
            specified_no_mi: false,
            patch_file: None,
            check_mi_against: None,
            value_tracing: false,
        }
    }

    fn c_stubs_info() -> BuildCStubsInfo {
        BuildCStubsInfo {
            effective_native_toolchain: system_cc_toolchain(),
            debug_info: false,
            opt_level: crate::model::CCOptLevel::None,
            cc_flags: Vec::new(),
        }
    }

    fn system_cc_toolchain() -> Toolchain {
        Toolchain::from_path_probe(CC {
            cc_kind: CCKind::SystemCC,
            cc_path: "cc".to_string(),
            ar_kind: ARKind::GnuAr,
            ar_path: "ar".to_string(),
            target_triple: None,
            is_env_override: false,
        })
    }

    fn runtime_info() -> BuildRuntimeInfo {
        BuildRuntimeInfo {
            effective_native_toolchain: system_cc_toolchain(),
            enable_backtrace: false,
            source_files: vec![PathBuf::from("runtime.c")],
            simdutf_objects: Vec::new(),
            native_allocator: NativeAllocator::Default,
        }
    }

    fn package_fixture(
        module_name: &str,
        package_path: &str,
    ) -> (DiscoverResult, ModuleDependencyGraph, PackageId) {
        let module_source = module(module_name);
        let (modules, module_id) =
            ModuleDependencyGraph::only_one_module(module_source.clone(), moon_mod(module_name));
        let package_path =
            PackagePath::new(package_path).expect("test package path should be valid");
        let supported_targets = supported_targets();
        let package = DiscoveredPackage {
            root_path: PathBuf::from(package_path.as_str()),
            module: module_id,
            fqn: PackageFQN::new(module_source, package_path.clone()),
            single_file_source_kind: None,
            manifest_path: Some(PathBuf::from(package_path.as_str()).join("moon.pkg.json")),
            raw: Box::new(moon_pkg(supported_targets.clone())),
            supported_targets_decl: SupportedTargetsDeclKind::Omitted,
            effective_supported_targets: supported_targets,
            source_files: Vec::new(),
            mbt_md_files: Vec::new(),
            mbtp_files: Vec::new(),
            c_stub_files: vec![PathBuf::from("native/stub.c")],
            c_stub_header_files: vec![PathBuf::from("native/stub.h")],
            virtual_mbti_files: Vec::new(),
            is_stdlib: false,
        };

        let mut packages = DiscoverResult::default();
        let package_id = packages.test_add_package(module_id, package_path, package);
        (packages, modules, package_id)
    }

    #[test]
    fn mono_layout_flattens_main_module_packages() {
        let main_module = module("username/hello");
        let dep_module = module("username/world");
        let layout = layout(
            TargetBackend::WasmGC,
            TargetLayoutMode::Mono {
                main_module: main_module.clone(),
            },
        );

        let main_pkg = PackageFQN::new(
            main_module,
            "lib"
                .parse::<PackagePath>()
                .expect("test package path should parse"),
        );
        let dep_pkg = PackageFQN::new(
            dep_module,
            "lib"
                .parse::<PackagePath>()
                .expect("test package path should parse"),
        );

        assert_eq!(
            layout.package_dir(&main_pkg),
            PathBuf::from("_build/wasm-gc/debug/build/lib"),
        );
        assert_eq!(
            layout.package_dir(&dep_pkg),
            PathBuf::from("_build/wasm-gc/debug/build/.mooncakes/username/world/lib"),
        );
    }

    #[test]
    fn workspace_layout_qualifies_all_packages_by_module() {
        let root_module = module("username/hello");
        let dep_module = module("username/world/v2");
        let layout = layout(TargetBackend::WasmGC, TargetLayoutMode::Workspace);

        let root_pkg = PackageFQN::new(
            root_module,
            "lib"
                .parse::<PackagePath>()
                .expect("test package path should parse"),
        );
        let dep_pkg = PackageFQN::new(
            dep_module,
            "lib"
                .parse::<PackagePath>()
                .expect("test package path should parse"),
        );

        assert_eq!(
            layout.package_dir(&root_pkg),
            PathBuf::from("_build/wasm-gc/debug/build/username/hello/lib"),
        );
        assert_eq!(
            layout.package_dir(&dep_pkg),
            PathBuf::from("_build/wasm-gc/debug/build/username/world/v2/lib"),
        );
    }

    #[test]
    fn workspace_proof_artifacts_are_qualified_by_module() {
        let layout = layout(TargetBackend::WasmGC, TargetLayoutMode::Workspace);
        for (module, package_path, expected_dir, expected_report) in [
            ("a/b", "", "_build/verif/a/b", "b.proof.json"),
            ("a/b/v2", "", "_build/verif/a/b/v2", "b.proof.json"),
            ("a/b", "lib", "_build/verif/a/b/lib", "lib.proof.json"),
            ("a/b/v2", "lib", "_build/verif/a/b/v2/lib", "lib.proof.json"),
        ] {
            let (packages, _, package) = package_fixture(module, package_path);
            let target = package.build_target(TargetKind::Source);
            let expected_dir = Path::new(expected_dir);

            assert_eq!(
                layout.prove_report_path(&packages, &target),
                expected_dir.join(expected_report),
            );
            assert_eq!(
                layout.emit_proof_whyml_path(&packages, &target).parent(),
                Some(expected_dir),
            );
            assert_eq!(
                layout.emit_proof_mi_path(&packages, &target).parent(),
                Some(expected_dir),
            );
            assert_eq!(layout.verif_package_dir(&packages, &target), expected_dir);
        }
    }

    #[test]
    fn generated_test_driver_diagnostic_path_follows_the_target_layout() {
        let (packages, modules, _) = package_fixture("username/hello", "ffi");
        let layout = layout(
            TargetBackend::WasmGC,
            TargetLayoutMode::Mono {
                main_module: modules.module_source(modules.input_module_ids()[0]).clone(),
            },
        );
        let reported = PathBuf::from("ffi/__generated_driver_for_internal_test.mbt");

        let physical = layout.generated_test_driver_diagnostic_path(&packages, &reported);

        assert_eq!(
            physical,
            Some(PathBuf::from(
                "_build/wasm-gc/debug/build/ffi/__generated_driver_for_internal_test.mbt"
            ))
        );
    }

    #[test]
    #[cfg(windows)]
    fn generated_test_driver_diagnostics_match_windows_path_spellings() {
        let (mut packages, modules, package) = package_fixture("username/hello", "ffi");
        let layout = layout(
            TargetBackend::WasmGC,
            TargetLayoutMode::Mono {
                main_module: modules.module_source(modules.input_module_ids()[0]).clone(),
            },
        );
        let filename = "__generated_driver_for_internal_test.mbt";
        let long_root = PathBuf::from(r"\\?\C:\project").join("segment\\".repeat(40));

        for (root, reported_root) in [
            (
                PathBuf::from(r"\\?\C:\project\ffi"),
                PathBuf::from(r"C:\project\ffi"),
            ),
            (
                PathBuf::from(r"C:\project\ffi"),
                PathBuf::from(r"\\?\C:\project\ffi"),
            ),
            (
                PathBuf::from(r"\\?\UNC\server\share\ffi"),
                PathBuf::from(r"\\server\share\ffi"),
            ),
            (long_root.clone(), long_root),
        ] {
            packages.get_package_mut(package).root_path = root;
            assert_eq!(
                layout.generated_test_driver_diagnostic_path(
                    &packages,
                    &reported_root.join(filename),
                ),
                Some(PathBuf::from("_build/wasm-gc/debug/build/ffi").join(filename)),
                "reported root {reported_root:?}, package root {:?}",
                packages.get_package(package).root_path,
            );
            assert_eq!(
                layout.generated_test_driver_diagnostic_path(
                    &packages,
                    &reported_root.join("other-package").join(filename),
                ),
                None,
            );
        }
    }

    #[test]
    fn artifact_resolver_resolves_check_package_interface() {
        let (packages, modules, package) = package_fixture("username/hello", "ffi");
        let resolver = ArtifactPathResolver::new(
            layout(
                TargetBackend::WasmGC,
                TargetLayoutMode::Mono {
                    main_module: modules.module_source(modules.input_module_ids()[0]).clone(),
                },
            ),
            None,
        );
        let target = package.build_target(TargetKind::Source);
        let info = build_target_info();

        assert_eq!(
            resolver.paths_for_artifact(
                &ArtifactKey::CheckMi {
                    package,
                    target_kind: target.kind,
                },
                BuildAction::Check {
                    target,
                    info: &info,
                },
                &packages,
                artifact_options(ExecutableArtifact::WasmGC { use_wat: false }),
            ),
            vec![PathBuf::from("_build/wasm-gc/debug/build/ffi/ffi.mi")],
        );
    }

    #[test]
    fn artifact_resolver_resolves_build_core_package_interface() {
        let (packages, modules, package) = package_fixture("username/hello", "ffi");
        let resolver = ArtifactPathResolver::new(
            layout(
                TargetBackend::WasmGC,
                TargetLayoutMode::Mono {
                    main_module: modules.module_source(modules.input_module_ids()[0]).clone(),
                },
            ),
            None,
        );
        let target = package.build_target(TargetKind::Source);
        let info = build_target_info();

        assert_eq!(
            resolver.paths_for_artifact(
                &ArtifactKey::BuildMi {
                    package,
                    target_kind: target.kind,
                },
                BuildAction::BuildCore {
                    target,
                    info: &info,
                },
                &packages,
                artifact_options(ExecutableArtifact::WasmGC { use_wat: false }),
            ),
            vec![PathBuf::from("_build/wasm-gc/debug/build/ffi/ffi.mi")],
        );
    }

    #[test]
    fn artifact_resolver_resolves_impl_check_package_interface() {
        let (packages, modules, package) = package_fixture("username/hello", "ffi");
        let resolver = ArtifactPathResolver::new(
            layout(
                TargetBackend::WasmGC,
                TargetLayoutMode::Mono {
                    main_module: modules.module_source(modules.input_module_ids()[0]).clone(),
                },
            ),
            None,
        );
        let target = package.build_target(TargetKind::Source);
        let mut info = build_target_info();
        info.check_mi_against = Some(target);

        assert_eq!(
            resolver.paths_for_artifact(
                &ArtifactKey::CheckMi {
                    package,
                    target_kind: target.kind,
                },
                BuildAction::Check {
                    target,
                    info: &info,
                },
                &packages,
                artifact_options(ExecutableArtifact::WasmGC { use_wat: false }),
            ),
            vec![PathBuf::from("_build/wasm-gc/debug/build/ffi/ffi.impl.mi")],
        );
    }

    #[test]
    fn injected_stdlib_impl_check_reads_the_installed_contract() {
        let (mut packages, _, package) = package_fixture("username/hello", "ffi");
        packages.get_package_mut(package).is_stdlib = true;
        let resolver = ArtifactPathResolver::new(
            layout(TargetBackend::WasmGC, TargetLayoutMode::Workspace),
            Some(PathBuf::from("toolchain/core")),
        );
        let target = package.build_target(TargetKind::Source);

        assert_eq!(
            resolver
                .mi_of_build_target_impl_virtual(&packages, &target)
                .into_path(),
            PathBuf::from("toolchain/core/_build/wasm-gc/release/bundle/ffi/ffi.mi"),
        );
    }

    #[test]
    fn artifact_resolver_resolves_proof_artifacts_with_matching_context() {
        let (packages, _, package) = package_fixture("username/hello", "ffi");
        let resolver = ArtifactPathResolver::new(
            layout(TargetBackend::WasmGC, TargetLayoutMode::Workspace),
            None,
        );
        let target = package.build_target(TargetKind::Source);
        let info = build_target_info();

        assert_eq!(
            resolver.paths_for_artifact(
                &ArtifactKey::ProofWhyml {
                    package,
                    target_kind: target.kind,
                },
                BuildAction::EmitProof {
                    target,
                    info: &info,
                },
                &packages,
                artifact_options(ExecutableArtifact::WasmGC { use_wat: false }),
            ),
            vec![
                resolver
                    .target_layout
                    .emit_proof_whyml_path(&packages, &target)
            ],
        );
    }

    #[test]
    fn prove_virtual_contract_and_proof_interfaces_have_distinct_paths() {
        let (packages, _, package) = package_fixture("username/hello", "ffi");
        let resolver = ArtifactPathResolver::new(
            TargetLayout::new(
                PathBuf::from("_build"),
                TargetLayoutMode::Workspace,
                crate::BuildConfiguration::new(TargetBackend::WasmGC, OptLevel::Debug),
                RunMode::Prove,
            ),
            None,
        );
        let target = package.build_target(TargetKind::Source);
        let info = build_target_info();
        let options = artifact_options(ExecutableArtifact::WasmGC { use_wat: false });

        let virtual_contract = resolver.paths_for_artifact(
            &ArtifactKey::VirtualContractMi { package },
            BuildAction::BuildVirtual {
                package,
                input: Path::new("pkg.mbti"),
            },
            &packages,
            options,
        );
        let proof_interface = resolver.paths_for_artifact(
            &ArtifactKey::ProofMi {
                package,
                target_kind: target.kind,
            },
            BuildAction::EmitProof {
                target,
                info: &info,
            },
            &packages,
            options,
        );

        assert_eq!(
            virtual_contract,
            vec![PathBuf::from(
                "_build/wasm-gc/debug/prove/username/hello/ffi/ffi.mi"
            )]
        );
        assert_eq!(
            proof_interface,
            vec![PathBuf::from(
                "_build/verif/username/hello/ffi/pkg_8_username_5_hello_3_ffi.mi"
            )]
        );
        assert_eq!(
            resolver
                .metadata_mi_of_build_target(&packages, &target, false,)
                .into_path(),
            proof_interface[0],
        );
    }

    #[test]
    fn artifact_resolver_resolves_c_stub_library_artifacts() {
        let (packages, modules, package) = package_fixture("username/hello", "ffi");
        let resolver = ArtifactPathResolver::new(
            layout(
                TargetBackend::Native,
                TargetLayoutMode::Mono {
                    main_module: modules.module_source(modules.input_module_ids()[0]).clone(),
                },
            ),
            None,
        );
        let info = c_stubs_info();
        assert_eq!(
            resolver.paths_for_artifact(
                &ArtifactKey::CStubLibrary { package },
                BuildAction::ArchiveOrLinkCStubs {
                    package,
                    info: &info,
                },
                &packages,
                artifact_options(ExecutableArtifact::NativeExecutable),
            ),
            vec![PathBuf::from(if cfg!(windows) {
                "_build/native/debug/build/ffi/libffi.lib"
            } else {
                "_build/native/debug/build/ffi/libffi.a"
            })],
        );
    }

    #[test]
    fn artifact_resolver_handles_non_package_artifacts() {
        let resolver = ArtifactPathResolver::new(
            layout(TargetBackend::Native, TargetLayoutMode::Workspace),
            None,
        );
        let (packages, modules, _) = package_fixture("username/hello", "ffi");
        let module = modules.input_module_ids()[0];
        let options = ArtifactPathOptions {
            executable: ExecutableArtifact::NativeExecutable,
            linked_core: LinkedCoreArtifact::NativeC { compressed: false },
        };

        assert_eq!(
            resolver.paths_for_artifact(
                &ArtifactKey::RuntimeLibrary,
                BuildAction::BuildRuntimeLib {
                    info: &runtime_info(),
                },
                &packages,
                options,
            ),
            vec![PathBuf::from(if cfg!(windows) {
                "_build/native/debug/build/libruntime.lib"
            } else {
                "_build/native/debug/build/libruntime.a"
            })],
        );
        assert_eq!(
            resolver.paths_for_artifact(
                &ArtifactKey::DocsDir { module },
                BuildAction::BuildDocs { module },
                &packages,
                options,
            ),
            vec![PathBuf::from("_build/doc")],
        );
    }

    #[test]
    fn native_executable_artifacts_keep_stable_suffix() {
        assert_eq!(ExecutableArtifact::NativeExecutable.extension(), ".exe");
        assert_eq!(ExecutableArtifact::LlvmExecutable.extension(), ".exe");
    }

    #[test]
    fn packages_metadata_paths_follow_the_compiler_contract() {
        let layout = TargetLayout::new(
            PathBuf::from("_build"),
            TargetLayoutMode::Workspace,
            crate::BuildConfiguration::new(TargetBackend::WasmGC, OptLevel::Debug),
            RunMode::Check,
        );

        assert_eq!(
            layout.packages_selector_path(),
            PathBuf::from("_build/packages.json")
        );
        assert_eq!(
            layout.packages_index_path(),
            PathBuf::from("_build/index.json")
        );
        assert_eq!(
            layout.packages_json_path(),
            PathBuf::from("_build/wasm-gc/debug/check/packages.json")
        );
    }

    #[test]
    fn proof_artifact_stem_is_stable_and_distinct() {
        let module = module("username/hello");
        let root_pkg = PackageFQN::new(module.clone(), PackagePath::empty());
        let nested_pkg = PackageFQN::new(
            module,
            "dep/internal_name"
                .parse::<PackagePath>()
                .expect("test package path should parse"),
        );

        assert_eq!(proof_artifact_stem(&root_pkg), "pkg_8_username_5_hello");
        assert_eq!(
            proof_artifact_stem(&nested_pkg),
            "pkg_8_username_5_hello_3_dep_14_internal_uname"
        );
        assert_ne!(
            proof_artifact_stem(&root_pkg),
            proof_artifact_stem(&nested_pkg)
        );
    }
}
