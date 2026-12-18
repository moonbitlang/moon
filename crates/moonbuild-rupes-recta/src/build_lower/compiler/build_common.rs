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

//! Common types and functionality shared between compiler command abstractions

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use moonutil::package::{PackageKind, RegexBackend};
use moonutil::package_features::ModuleFeatures;

use crate::BuildConfiguration;
use crate::build_lower::compiler::{
    CompiledPackageName, ErrorFormat, MOONC_DENY_WARNING_SET, MOONC_SUPPRESS_WARNING_SET,
    MiDependency, VirtualPackageImplementation, WarnAlertConfig,
};
use crate::model::TargetKind;

/// Required (non-default) fields shared between different build-like commands of `moonc`
#[derive(Debug)]
pub(crate) struct BuildCommonInput<'a> {
    /// Regular input files, including sources and mbt.md files
    pub mbt_sources: &'a [PathBuf],
    /// Sources that only needs doctest extraction
    pub doctest_only_sources: &'a [PathBuf],
    /// MI deps required to resolve interfaces
    pub mi_deps: &'a [MiDependency<'a>],
    /// The name of the current package
    pub package_name: CompiledPackageName<'a>,
    /// The source directory of the current package
    pub package_source: Cow<'a, Path>,
    /// Path to `all_pkgs.json` which contains all packages' artifacts for
    /// resolving indirect dependencies
    pub all_pkgs_json_path: PathBuf,

    // Target configuration
    /// Source-visible configuration selected for this build.
    pub configuration: BuildConfiguration,
    /// Target kind (source/test/etc.)
    pub target_kind: TargetKind,
    /// Active Cargo-style features of the package's module.
    pub features: &'a ModuleFeatures,
}

impl<'a> BuildCommonInput<'a> {
    /// Construct the required part from its required params
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        mbt_sources: &'a [PathBuf],
        doctest_only_sources: &'a [PathBuf],
        mi_deps: &'a [MiDependency<'a>],
        package_name: CompiledPackageName<'a>,
        package_source: impl Into<Cow<'a, Path>>,
        all_pkgs_json_path: PathBuf,
        configuration: BuildConfiguration,
        target_kind: TargetKind,
        features: &'a ModuleFeatures,
    ) -> Self {
        Self {
            mbt_sources,
            doctest_only_sources,
            mi_deps,
            package_name,
            package_source: package_source.into(),
            all_pkgs_json_path,
            configuration,
            target_kind,
            features,
        }
    }

    /// Add MBT source files as arguments
    pub(crate) fn add_mbt_sources(&self, args: &mut Vec<String>) {
        for mbt_file in self.mbt_sources {
            args.push(dunce::simplified(mbt_file).display().to_string());
        }
    }

    /// Add doctest-only MBT sources as -doctest-only pairs
    pub(crate) fn add_doctest_only_sources(&self, args: &mut Vec<String>) {
        for src in self.doctest_only_sources {
            args.extend([
                "-doctest-only".to_string(),
                dunce::simplified(src).display().to_string(),
            ]);
        }
    }

    /// Add MI dependencies arguments
    pub(crate) fn add_mi_dependencies(&self, args: &mut Vec<String>) {
        for mi_dep in self.mi_deps {
            args.extend(["-i".to_string(), mi_dep.to_alias_arg()]);
        }
    }

    /// Add package configuration arguments
    pub(crate) fn add_package_config(&self, args: &mut Vec<String>) {
        args.extend(["-pkg".to_string(), self.package_name.to_string()]);
    }

    /// Add package source definition arguments
    pub(crate) fn add_package_sources(&self, args: &mut Vec<String>) {
        args.extend([
            "-pkg-sources".to_string(),
            format!(
                "{}:{}",
                self.package_name,
                dunce::simplified(&self.package_source).display()
            ),
        ]);
    }

    /// Add the backend and source cfg used by moonc to compile this package.
    pub(crate) fn add_target_backend(&self, args: &mut Vec<String>) {
        args.extend([
            "-target".to_string(),
            self.configuration.backend.to_flag().to_string(),
        ]);
        if let Some(windows) = self.configuration.windows_cfg_override() {
            // FIXME: Pass the target OS once moonc defines named defaults beyond Windows.
            // Until then an empty value disables `platform="windows"` for non-Windows targets.
            let cfg = if windows {
                "platform=windows"
            } else {
                "platform="
            };
            args.extend(["-cfg".to_owned(), cfg.to_owned()]);
        }
        for feature in &self.features.enabled {
            args.extend(["-cfg".to_owned(), format!("feature={feature}")]);
        }
    }

    /// Add white/black box test arguments
    pub(crate) fn add_test_args(&self, args: &mut Vec<String>) {
        match self.target_kind {
            TargetKind::WhiteboxTest => args.push("-whitebox-test".into()),
            TargetKind::BlackboxTest => {
                args.push("-blackbox-test".into());
                args.push("-include-doctests".into());
            }
            TargetKind::Source | TargetKind::InlineTest | TargetKind::SubPackage => {}
        }
    }

    pub(crate) fn add_test_mode_args(&self, args: &mut Vec<String>) {
        if self.target_kind.is_test() {
            args.push("-test-mode".into())
        }
    }

    /// Emit -include-doctests for blackbox
    pub(crate) fn add_include_doctests_if_blackbox(&self, args: &mut Vec<String>) {
        if matches!(self.target_kind, TargetKind::BlackboxTest) {
            args.push("-include-doctests".to_string());
        }
    }

    /// Emit test kind flags
    pub(crate) fn add_test_kind_flags(&self, args: &mut Vec<String>) {
        match self.target_kind {
            TargetKind::WhiteboxTest => args.push("-whitebox-test".to_string()),
            TargetKind::BlackboxTest => args.push("-blackbox-test".to_string()),
            _ => {}
        }
    }

    /// Emit -all-pkgs argument
    pub(crate) fn add_all_pkgs_json(&self, args: &mut Vec<String>) {
        args.extend([
            "-all-pkgs".to_string(),
            dunce::simplified(&self.all_pkgs_json_path)
                .display()
                .to_string(),
        ]);
    }
}

/// Defaultable fields shared between different build-like commands of `moonc`
#[derive(Debug)]
pub(crate) struct BuildCommonConfig<'a> {
    // Basic command structure
    pub error_format: ErrorFormat,

    // Warning configuration
    pub deny_warn: bool,
    pub warn_config: WarnAlertConfig<'a>,

    // Input files

    // Package configuration
    pub pkgtype: PackageKind,
    pub regex_backend: Option<RegexBackend>,

    /// Module directory (parent of moon.mod.json)
    pub workspace_root: Option<Cow<'a, Path>>,

    // Virtual package handling
    // FIXME: better abstraction
    pub check_mi: Option<Cow<'a, Path>>,
    pub virtual_implementation: Option<VirtualPackageImplementation<'a>>,

    // Optional patch file
    pub patch_file: Option<Cow<'a, Path>>,

    // Emit -no-mi if true
    pub no_mi: bool,

    // Emit -value-tracing if true
    pub value_tracing: bool,
}

impl<'a> Default for BuildCommonConfig<'a> {
    fn default() -> Self {
        Self {
            error_format: ErrorFormat::Regular,
            deny_warn: false,
            warn_config: WarnAlertConfig::Default,
            pkgtype: PackageKind::Library,
            regex_backend: None,
            workspace_root: None,
            check_mi: None,
            virtual_implementation: None,
            patch_file: None,
            no_mi: false,
            value_tracing: false,
        }
    }
}

impl<'a> BuildCommonConfig<'a> {
    /// Add error format arguments
    pub(crate) fn add_error_format(&self, args: &mut Vec<String>) {
        if matches!(self.error_format, ErrorFormat::Json) {
            args.extend(["-error-format".to_string(), "json".to_string()]);
        }
    }

    /// Add the warning selection expression, with deny promotion appended last
    /// when `--deny-warn` is enabled.
    pub(crate) fn add_warning_options(&self, args: &mut Vec<String>) {
        let mut warn_list = match &self.warn_config {
            WarnAlertConfig::Default => String::new(),
            WarnAlertConfig::List(warn_list) => warn_list.to_string(),
            WarnAlertConfig::Suppress => MOONC_SUPPRESS_WARNING_SET.to_string(),
        };
        if self.deny_warn {
            // `moonc -w` parses the list left-to-right. `@a` promotes active
            // warnings to errors, so it must come after opt-ins like `+missing_doc`.
            warn_list.push_str(MOONC_DENY_WARNING_SET);
        }
        if !warn_list.is_empty() {
            args.extend(["-w".to_string(), warn_list]);
        }
    }

    /// Add the compiler options selected for this package.
    pub(crate) fn add_package_options(&self, args: &mut Vec<String>) {
        args.push("-pkg-type".to_string());
        args.push(self.pkgtype.as_str().to_string());
        if let Some(backend) = self.regex_backend {
            args.extend(["-regex-backend".into(), backend.to_flag().into()]);
        }
    }

    /// Add virtual package check arguments
    pub(crate) fn add_virtual_package_check(&self, args: &mut Vec<String>) {
        if let Some(check_mi_path) = &self.check_mi {
            args.extend([
                "-check-mi".to_string(),
                dunce::simplified(check_mi_path).display().to_string(),
            ]);
        }
    }

    /// Add virtual package implementation arguments (with different behavior for check vs build-package)
    pub(crate) fn add_virtual_package_implementation_check(&self, args: &mut Vec<String>) {
        if let Some(impl_virtual) = &self.virtual_implementation {
            args.extend([
                "-check-mi".to_string(),
                dunce::simplified(&impl_virtual.mi_path)
                    .display()
                    .to_string(),
                "-pkg-sources".to_string(),
                format!(
                    "{}:{}",
                    impl_virtual.package_name,
                    dunce::simplified(&impl_virtual.package_path).display()
                ),
            ]);
        }
    }

    /// Add virtual package implementation arguments for build-package.
    /// Note: does NOT emit -no-mi. The caller must control `-no-mi` via
    /// [BuildCommonConfig::no_mi] and let [BuildCommonConfig::add_no_mi] handle
    /// emission.
    pub(crate) fn add_virtual_package_implementation_build(&self, args: &mut Vec<String>) {
        if let Some(impl_virtual) = &self.virtual_implementation {
            args.extend([
                "-check-mi".to_string(),
                dunce::simplified(&impl_virtual.mi_path)
                    .display()
                    .to_string(),
                "-impl-virtual".to_string(),
                "-pkg-sources".to_string(),
                format!(
                    "{}:{}",
                    impl_virtual.package_name,
                    dunce::simplified(&impl_virtual.package_path).display()
                ),
            ]);
        }
    }

    /// Add workspace root flag (module directory)
    pub(crate) fn add_workspace_root(&self, args: &mut Vec<String>) {
        // Note: -workspace-path is not supported for link-core yet. Builders that
        // emit link-core must not include it. The specific builders decide whether
        // to add this flag; this common helper is only used by check/build-package.
        if let Some(ws) = &self.workspace_root {
            args.extend([
                "-workspace-path".to_string(),
                dunce::simplified(ws).display().to_string(),
            ]);
        }
    }

    /// Emit -patch-file
    pub(crate) fn add_patch_file_moonc(&self, args: &mut Vec<String>) {
        if let Some(patch) = &self.patch_file {
            args.extend([
                "-patch-file".to_string(),
                dunce::simplified(patch).display().to_string(),
            ]);
        }
    }

    /// Emit -no-mi if enabled
    pub(crate) fn add_no_mi(&self, args: &mut Vec<String>) {
        if self.no_mi {
            args.push("-no-mi".to_string());
        }
    }

    /// Emit -enable-value-tracing if enabled
    pub(crate) fn add_enable_value_tracing(&self, args: &mut Vec<String>) {
        if self.value_tracing {
            args.push("-enable-value-tracing".to_string());
        }
    }
}
