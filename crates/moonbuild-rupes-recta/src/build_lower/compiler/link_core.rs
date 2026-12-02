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

//! Abstraction for `moonc link-core`.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use moonutil::package::{ImportMemory, JsFormat, MemoryLimits};
use moonutil::target::TargetBackend;

use crate::build_lower::compiler::{
    CmdlineAbstraction, CompilationFlags, CompiledPackageName, PackageSource,
};
use crate::model::DirectObjectTarget;

/// Abstraction for `moonc link-core`.
///
/// This struct reuses existing structures and keeps a stable argument order.
#[derive(Debug)]
pub(crate) struct MooncLinkCore<'a> {
    // Input/Output configuration
    /// The `.core` file dependencies to link.
    ///
    /// Due to `moonc`'s restrictions, this list **must be in topological-sorted
    /// order**. Failing to do so will result in a mismatch in the initializer
    /// order of the linked output, and eventually lead to runtime errors.
    pub core_deps: &'a [PathBuf],
    /// THe main package to link. This package should contain the `main`
    /// function/entry point, if applicable.
    pub main_package: CompiledPackageName<'a>,
    /// Compile the main package into a library object (`-pkg-type library`):
    /// a relocatable wasm1 object that defines all of the package's
    /// non-generic functions and values for `moonc wasm-ld`. Requires a `.o`
    /// output on the wasm target.
    pub library_object: bool,
    /// The linked output file's path.
    ///
    /// This should be the `.wasm`/`.wat`/`.js`/`.c`/`.o`/`.obj` file depending
    /// on the target backend and platform.
    pub output_path: Cow<'a, Path>,
    /// The path to the `moon.pkg.json` file of the main package, whose link
    /// configuration applies to the output.
    pub pkg_config_path: Option<Cow<'a, Path>>,

    // Package configuration
    /// The package name to source path mapping of all packages involved in the build.
    pub package_sources: &'a [PackageSource<'a>],
    /// Source mapping for the prebuilt standard library, absent when building core itself.
    pub stdlib_core_source: Option<PackageSource<'a>>,

    // Target and compilation configuration
    /// The target backend to link for.
    pub target_backend: TargetBackend,
    /// Target for direct object emission under the native backend, if selected.
    pub direct_object_target: Option<DirectObjectTarget>,
    /// Compilation flags - reuse existing structure, symbols maps to -g, no_opt maps to -O0
    pub flags: CompilationFlags,
    /// Whether this project is linked to be used for testing. Test projects
    /// enables special configs that is not applicable to a normal
    /// executable/library.
    pub test_mode: bool,
    /// List of functions to export in the final (WebAssembly/JS) output.
    pub exports: Option<&'a [String]>,

    /// WebAssembly specific configuration
    pub wasm_config: WasmConfig<'a>,

    /// JavaScript specific configuration
    pub js_config: Option<JsConfig>,

    /// Extra options passed from user configuration.
    pub extra_link_opts: &'a [String],
    /// Whether the selected native toolchain targets MSVC.
    #[cfg(target_os = "windows")]
    pub native_toolchain_is_msvc: bool,
}

/// WebAssembly-specific linking configuration
#[derive(Debug, Default)]
pub(crate) struct WasmConfig<'a> {
    /// A human-readable module name stored in the optional WebAssembly `name`
    /// custom section. This is debugging information, not trusted provenance.
    pub module_name: Option<Cow<'a, str>>,
    /// Whether to enable WASI-oriented linking.
    pub wasi: bool,
    pub use_js_builtin_string: bool,
    pub imported_string_constants: Option<&'a str>,
    /// Whether to select the MoonBit TLSF allocator for linear-memory Wasm.
    pub new_allocator: bool,
    /// Enable trial-deletion cycle collection for the linear-memory Wasm backend.
    pub collect_ref_cycle: bool,
    /// The name of the exported WASM memory, if any.
    ///
    /// See: https://www.w3.org/TR/2019/REC-wasm-core-1-20191205/#exports%E2%91%A0
    pub export_memory_name: Option<Cow<'a, str>>,
    /// The import memory configuration, if any.
    ///
    /// See: https://www.w3.org/TR/2019/REC-wasm-core-1-20191205/#imports%E2%91%A0
    pub import_memory: Option<&'a ImportMemory>,
    /// Memory limits configuration
    ///
    /// See: https://www.w3.org/TR/2019/REC-wasm-core-1-20191205/#syntax-limits
    pub memory_limits: Option<&'a MemoryLimits>,
    /// Whether to enable shared memory
    ///
    /// See: https://developer.mozilla.org/en-US/docs/WebAssembly/Guides/Understanding_the_text_format#shared_memories
    pub shared_memory: Option<bool>,
    /// The starting address of the heap in WASM linear memory.
    ///
    /// As the WASM linear memory only grows upwards, this affects the size of
    /// the stack data segment. A value too small may cause the stack to be too
    /// small and overflow during runtime, while a value too large may waste
    /// memory.
    pub heap_start_address: Option<u32>,
    /// Extra link flags to pass to the WASM linker.
    pub link_flags: Option<&'a [String]>,
}

/// JavaScript-specific linking configuration
#[derive(Debug)]
pub(crate) struct JsConfig {
    /// The output format of the script, see [JsFormat].
    pub format: Option<JsFormat>,
    /// Whether to skip generating TypeScript declaration files.
    pub no_dts: bool,
}

impl CmdlineAbstraction for MooncLinkCore<'_> {
    fn to_args(&self, args: &mut Vec<String>) {
        // Command name
        args.push("link-core".into());

        // Core dependencies (input files) first
        for core_dep in self.core_deps {
            args.push(dunce::simplified(core_dep).to_string_lossy().into_owned());
        }

        // Main package specification
        args.push("-main".to_string());
        args.push(self.main_package.to_string());
        if self.library_object {
            args.push("-pkg-type".to_string());
            args.push("library".to_string());
        }

        // Output file
        args.push("-o".to_string());
        args.push(dunce::simplified(&self.output_path).display().to_string());

        if self.test_mode {
            args.push("-test-mode".to_string());
        }

        // Package configuration path
        if let Some(pkg_config_path) = &self.pkg_config_path {
            args.push("-pkg-config-path".to_string());
            args.push(dunce::simplified(pkg_config_path).display().to_string());
        }

        // Package sources (using existing to_arg method)
        for pkg_source in self.package_sources {
            args.push("-pkg-sources".to_string());
            args.push(pkg_source.to_arg());
        }

        // Source mapping for the prebuilt standard library.
        if let Some(ref stdlib_core) = self.stdlib_core_source {
            args.push("-pkg-sources".to_string());
            args.push(stdlib_core.to_arg());
        }

        if self.test_mode {
            args.push("-exported_functions".to_string());
            args.push(
                "moonbit_test_driver_internal_execute,moonbit_test_driver_finish".to_string(),
            );
        }

        // JavaScript configuration
        if let Some(js_config) = &self.js_config {
            if let Some(format) = js_config.format {
                args.push("-js-format".to_string());
                args.push(format.to_flag().to_string());
            }
            if js_config.no_dts {
                args.push("-no-dts".to_string());
            }
        }

        // Target backend
        args.push("-target".to_string());
        args.push(
            self.direct_object_target
                .map(DirectObjectTarget::moonc_target_flag)
                .unwrap_or_else(|| self.target_backend.to_flag())
                .to_string(),
        );

        // Debug and optimization flags (using CompilationFlags)
        // symbols maps to -g, no_opt maps to -O0
        if self.flags.symbols {
            args.push("-g".to_string());
        }
        if self.flags.no_opt {
            args.push("-O0".to_string());
        }
        if self.flags.stacktrace {
            args.push("-stacktrace".to_string());
        }

        // Source map
        if self.flags.source_map {
            args.push("-source-map".to_string());
        }

        // WebAssembly exports
        if let Some(exports) = self.exports
            && !exports.is_empty()
            && !self.test_mode
        // when it's test mode, we only export test driver utils
        {
            args.push(format!("-exported_functions={}", exports.join(",")));
        }

        // WASM-specific config
        if self.target_backend.is_wasm() {
            if self.target_backend == TargetBackend::Wasm && self.wasm_config.collect_ref_cycle {
                args.push("-enable-trial-deletion".to_string());
            }
            if let Some(module_name) = &self.wasm_config.module_name {
                args.push("-wasm-module-name".to_string());
                args.push(module_name.to_string());
            }

            // Keep WASI and user memory settings independent. `moonc` has one
            // linear memory here, so `-wasi` and custom memory exports create
            // aliases to that same memory instead of requiring multi-memory.
            if self.wasm_config.wasi {
                args.push("-wasi".to_string());
            }

            if self.wasm_config.new_allocator {
                args.push("-allocator".to_string());
                args.push("tlsf-mbt".to_string());
            }

            if self.wasm_config.use_js_builtin_string {
                args.push("-use-js-builtin-string".into());
            }
            if let Some(module) = self.wasm_config.imported_string_constants {
                args.extend(["-imported-string-constants".into(), module.into()]);
            }

            // Export memory name
            if let Some(export_memory_name) = &self.wasm_config.export_memory_name {
                args.push("-export-memory-name".to_string());
                args.push(export_memory_name.to_string());
            }

            // Import memory
            if let Some(import_memory) = self.wasm_config.import_memory {
                args.push("-import-memory-module".to_string());
                args.push(import_memory.module.clone());
                args.push("-import-memory-name".to_string());
                args.push(import_memory.name.clone());
            }

            // Memory limits
            if let Some(memory_limits) = self.wasm_config.memory_limits {
                args.push("-memory-limits-min".to_string());
                args.push(memory_limits.min.to_string());
                args.push("-memory-limits-max".to_string());
                args.push(memory_limits.max.to_string());
            }

            // Shared memory
            if let Some(shared_memory) = self.wasm_config.shared_memory
                && shared_memory
            {
                args.push("-shared-memory".to_string());
            }

            // Heap start address
            if let Some(heap_start_address) = self.wasm_config.heap_start_address {
                args.push("-heap-start-address".to_string());
                args.push(heap_start_address.to_string());
            }

            // Link flags
            if let Some(link_flags) = self.wasm_config.link_flags {
                for flag in link_flags {
                    args.push(flag.clone());
                }
            }
        }

        // Extra link options
        for opt in self.extra_link_opts {
            args.push(opt.to_string());
        }

        // Windows-specific LLVM target workaround
        // FIXME: We should always provide target info for LLVM
        #[cfg(target_os = "windows")]
        if self.target_backend == TargetBackend::LLVM && self.native_toolchain_is_msvc {
            args.push("-llvm-target".to_string());
            args.push("x86_64-pc-windows-msvc".to_string());
        }
    }
}
