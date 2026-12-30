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

//! Resolve build environment inputs into the existing compile configuration.

use moonbuild_rupes_recta::BuildConfiguration;
use moonbuild_rupes_recta::{
    CompileConfig, ResolvedProject, RunMode,
    model::{
        BackendConfig, DebugInfoRequest, DirectObjectTarget, ENV_MOON_COMPRESSED_C,
        ENV_MOON_WASM_OPT, ENV_MOONBIT_NEW_NATIVE,
    },
    target_layout::{ArtifactPathResolver, TargetLayout, stdlib_core_path, stdlib_mi_path},
};
use moonutil::{
    compiler_flags, cond_expr::OptLevel, resolution::ModuleSourceKind, target::TargetBackend,
};
use std::path::Path;

/// Select source-visible configuration before resolving packages. Only a global
/// compiler override can select the platform for both application and core.
pub fn select_configuration(
    backend: TargetBackend,
    profile: OptLevel,
    action: RunMode,
) -> anyhow::Result<BuildConfiguration> {
    let mut config = BuildConfiguration::new(backend, profile);
    // TODO: Include test and bench once moonc gen-test-info accepts the same source cfg.
    if backend == TargetBackend::Native
        && matches!(action, RunMode::Check | RunMode::Build | RunMode::Run)
        && let Some(os) =
            compiler_flags::global_compiler()?.and_then(|compiler| compiler.target_os())
    {
        config.target_os = os.parse().map_err(anyhow::Error::msg)?;
    }
    Ok(config)
}

/// Capture only the environment inputs used by the selected backend.
pub fn prepare_backend(
    target_backend: TargetBackend,
    output_wat: bool,
    wasi_link: bool,
) -> anyhow::Result<BackendConfig> {
    let collect_ref_cycle = std::env::var("MOON_COLLECT_REF_CYCLE").as_deref() == Ok("1");
    Ok(match target_backend {
        TargetBackend::Wasm => BackendConfig::Wasm {
            use_wat: output_wat,
            wasi_link: wasi_link && std::env::var("MOON_WASI_LINK").as_deref() != Ok("0"),
            new_allocator: std::env::var("MOON_WASM_NEW_ALLOCATOR").as_deref() == Ok("1"),
            collect_ref_cycle,
            separate_compilation: std::env::var("MOON_SEPARATE_COMPILATION").as_deref() != Ok("0"),
            wasm_opt: std::env::var(ENV_MOON_WASM_OPT).as_deref() != Ok("0"),
        },
        TargetBackend::WasmGC => BackendConfig::WasmGc {
            use_wat: output_wat,
        },
        TargetBackend::Js => BackendConfig::Js,
        TargetBackend::Native => {
            let direct_object_candidate = match std::env::var(ENV_MOONBIT_NEW_NATIVE).as_deref() {
                Ok("0") => None,
                // FIXME: Use the requested architecture once Native has an explicit target.
                // An x64 Moon on ARM64 Windows currently selects x64 direct objects.
                _ => DirectObjectTarget::from_host(std::env::consts::ARCH, std::env::consts::OS),
            };
            let compressed_c = std::env::var(ENV_MOON_COMPRESSED_C).as_deref() != Ok("0");
            BackendConfig::Native {
                direct_object_candidate,
                allocator: compiler_flags::NativeAllocator::from_env()?,
                collect_ref_cycle,
                compressed_c,
                compiler_paths: compiler_flags::CompilerPaths::from_moon_dirs(),
            }
        }
        TargetBackend::LLVM => BackendConfig::Llvm {
            allocator: compiler_flags::NativeAllocator::from_env()?,
            compiler_paths: compiler_flags::CompilerPaths::from_moon_dirs(),
        },
    })
}

/// Prepare artifact paths and compiler settings for the selected configuration.
/// The prepared backend must match that selection; `CompileConfig` validates it.
pub fn prepare_config(
    resolved_project: &ResolvedProject,
    target_dir: &Path,
    configuration: BuildConfiguration,
    backend: BackendConfig,
    action: RunMode,
    debug_info: DebugInfoRequest,
) -> CompileConfig {
    let target_backend = configuration.backend;
    // Module preparation has already selected the stdlib used for discovery.
    // Reuse its root for artifacts; a local core project has no injected stdlib.
    let modules = &resolved_project.module_graph;
    let stdlib_path = modules.stdlib().map(|id| {
        let ModuleSourceKind::Stdlib(path) = modules.module_source(id).source() else {
            unreachable!("injected stdlib must have a stdlib module source");
        };
        path.clone()
    });
    // Select one coherent artifact set for this backend. A partial bundle
    // must not mix installed interfaces with freshly compiled dependencies.
    // RR then provides the required interfaces using the normal dependency
    // layout, without writing into the toolchain or observing the filesystem.
    let stdlib_path = stdlib_path.filter(|root| {
        // Installed native bundles were compiled with moonc's host platform.
        if configuration.windows_cfg_override().is_some() {
            return false;
        }
        resolved_project
            .pkg_dirs
            .all_packages(false)
            .filter(|(_, pkg)| {
                pkg.is_stdlib && pkg.effective_supported_targets.contains(&target_backend)
            })
            .flat_map(|(_, pkg)| {
                // A virtual implementation uses its contract's interface.
                let interface = (!pkg.is_virtual_impl())
                    .then(|| stdlib_mi_path(root, target_backend, &pkg.fqn));
                let core_ir = pkg
                    .has_implementation()
                    .then(|| stdlib_core_path(root, target_backend, &pkg.fqn));
                interface.into_iter().chain(core_ir)
            })
            .all(|artifact| artifact.is_file())
    });
    let target_layout = TargetLayout::from_resolved_project(
        target_dir.to_owned(),
        resolved_project,
        configuration,
        action,
    );
    // Both profiles link the same release objects. Treat builtin as the
    // presence check for the whole set so older bundles need just one probe.
    let use_wasm_objects = matches!(
        action,
        RunMode::Build | RunMode::Run | RunMode::Test | RunMode::Bench
    ) && backend.supports_prebuilt_wasm_objects()
        && stdlib_path.as_ref().is_some_and(|root| {
            moonutil::toolchain::core_package_wasm_object_in(root, "builtin", "builtin").is_file()
        });
    let paths = ArtifactPathResolver::new(target_layout, stdlib_path)
        .with_stdlib_wasm_objects(use_wasm_objects);
    let mut config = CompileConfig::new(configuration, backend, action, paths);
    config.debug_info = debug_info;
    config
}
