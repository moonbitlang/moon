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

#![allow(clippy::disallowed_methods)] // These tests exercise manifest discovery.

use moonbuild_rupes_recta::{
    BuildConfiguration, CompileConfig, DiscoveryConfig, ResolvedProject, RunMode,
    build_lower::lower_build_plan,
    build_plan::{ArtifactKey, InputDirective, build_plan},
    discover_synced_project,
    intent::UserIntent,
    model::{BackendConfig, PackageId, TargetKind},
    target_layout::{ArtifactPathResolver, TargetLayout},
};
use moonutil::{
    compiler_flags::{CompilerPaths, NativeAllocator},
    cond_expr::OptLevel,
    manifest::read_module_desc_file_in_dir,
    resolution::{DirSyncResult, ModuleDependencyGraph, ModuleSource},
    target::TargetBackend::{self, LLVM, Native},
};

type PackageFixture<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

fn resolve_module(packages: &[PackageFixture<'_>]) -> (tempfile::TempDir, ResolvedProject) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("moon.mod"),
        "name = \"example/native_link\"\n",
    )
    .unwrap();
    for (path, manifest, files) in packages {
        let root = dir.path().join(path);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("moon.pkg"), manifest).unwrap();
        for (name, content) in *files {
            std::fs::write(root.join(name), content).unwrap();
        }
    }
    let module = read_module_desc_file_in_dir(dir.path()).unwrap();
    let source = ModuleSource::from_local_module(&module, dir.path()).unwrap();
    let (module_graph, mid) = ModuleDependencyGraph::only_one_module(source, module);
    let mut module_dirs = DirSyncResult::new();
    module_dirs.insert(mid, dir.path().to_owned());
    let config = DiscoveryConfig::default();
    let discovered =
        discover_synced_project(&config, (module_graph, module_dirs), &mut Vec::new()).unwrap();
    let resolved = discovered
        .resolve_packages(TargetBackend::all())
        .into_result()
        .unwrap();
    (dir, resolved)
}

fn find_pkg(resolved: &ResolvedProject, fqn: &str) -> PackageId {
    resolved
        .pkg_dirs
        .all_packages(true)
        .find_map(|(id, pkg)| (pkg.fqn.to_string() == fqn).then_some(id))
        .unwrap_or_else(|| panic!("package {fqn} not found"))
}

fn native_backend_config(backend: TargetBackend) -> BackendConfig {
    let compiler_paths = CompilerPaths::from_moon_dirs();
    match backend {
        Native => BackendConfig::Native {
            direct_object_candidate: None,
            allocator: NativeAllocator::System,
            collect_ref_cycle: false,
            compressed_c: false,
            compiler_paths,
        },
        LLVM => BackendConfig::Llvm {
            allocator: NativeAllocator::System,
            compiler_paths,
        },
        other => panic!("unexpected backend {other:?}"),
    }
}

fn executable_link_args(
    dir: &tempfile::TempDir,
    resolved: &ResolvedProject,
    run_mode: RunMode,
    package: PackageId,
    target_kind: TargetKind,
) -> Vec<String> {
    let configuration = BuildConfiguration::new(Native, OptLevel::Debug);
    let config = CompileConfig::new(
        configuration,
        native_backend_config(Native),
        run_mode,
        ArtifactPathResolver::new(
            TargetLayout::from_resolved_project(
                dir.path().join("_build"),
                resolved,
                configuration,
                run_mode,
            ),
            None,
        ),
    );
    let artifact = ArtifactKey::Executable {
        package,
        target_kind,
    };
    let plan = build_plan(
        resolved,
        &config,
        [artifact.clone()].into_iter(),
        &InputDirective::default(),
        None,
        &mut Vec::new(),
    )
    .expect("build plan should succeed");
    let execution =
        lower_build_plan(resolved, &plan, &config, &[]).expect("lowering should succeed");
    let exe_path = execution
        .requested_artifact_paths()
        .find_map(|(key, paths)| (key == &artifact).then(|| paths[0].clone()))
        .expect("requested executable path should exist");
    let producer = execution
        .declared_output(&exe_path)
        .expect("executable output should have a producer")
        .producer();
    execution.action(producer).command().args().to_vec()
}

#[test]
fn library_with_cc_link_flags_requests_core_ir_not_executable() {
    let (_dir, resolved) = resolve_module(&[
        (
            "lib_implicit",
            r#"options(link: { "native": { "cc-link-flags": "-lsqlite3" } })"#,
            &[("lib.mbt", "pub fn a() -> Int { 1 }\n")],
        ),
        (
            "lib_explicit",
            "pkgtype(kind: \"library\")\noptions(link: { \"native\": { \"cc-link-flags\": \"-lz\" } })\n",
            &[("lib.mbt", "pub fn b() -> Int { 2 }\n")],
        ),
    ]);
    let implicit = find_pkg(&resolved, "example/native_link/lib_implicit");
    let explicit = find_pkg(&resolved, "example/native_link/lib_explicit");

    for backend_kind in [Native, LLVM] {
        let backend = native_backend_config(backend_kind);
        for pkg in [implicit, explicit] {
            let mut out = Vec::new();
            let mut skipped = Vec::new();
            UserIntent::Build(pkg)
                .append_artifacts(
                    &resolved,
                    &mut out,
                    &mut skipped,
                    &InputDirective::default(),
                    &backend,
                )
                .unwrap();
            assert_eq!(
                out,
                vec![ArtifactKey::CoreIr {
                    package: pkg,
                    target_kind: TargetKind::Source,
                }],
                "library package with cc-link-flags must build CoreIr, not Executable on {backend_kind:?}"
            );
        }
    }
}

#[test]
fn executable_inherits_cc_link_flags_from_library_dependencies() {
    let (dir, resolved) = resolve_module(&[
        (
            "leaf",
            r#"options(link: { "native": { "cc-link-flags": "-lleaf" } })"#,
            &[("leaf.mbt", "pub fn leaf() -> Int { 1 }\n")],
        ),
        (
            "mid",
            r#"
import { "example/native_link/leaf" }
pkgtype(kind: "library")
options(link: { "native": { "cc-link-flags": "-lmid" } })
"#,
            &[("mid.mbt", "pub fn mid() -> Int { @leaf.leaf() + 1 }\n")],
        ),
        (
            "cmd",
            r#"
import { "example/native_link/mid" }
pkgtype(kind: "executable")
options(link: { "native": { "cc-link-flags": "-lcmd" } })
"#,
            &[("main.mbt", "fn main { println(@mid.mid()) }\n")],
        ),
    ]);

    let cmd = find_pkg(&resolved, "example/native_link/cmd");
    let args = executable_link_args(&dir, &resolved, RunMode::Build, cmd, TargetKind::Source);
    let cmd_pos = args
        .iter()
        .position(|a| a == "-lcmd")
        .expect("missing -lcmd");
    let mid_pos = args
        .iter()
        .position(|a| a == "-lmid")
        .expect("missing -lmid");
    let leaf_pos = args
        .iter()
        .position(|a| a == "-lleaf")
        .expect("missing -lleaf");
    assert!(
        cmd_pos < mid_pos && mid_pos < leaf_pos,
        "expected link flags in consumer-before-provider order, got {args:?}"
    );
}

#[test]
fn library_test_executable_retains_own_cc_link_flags() {
    let (dir, resolved) = resolve_module(&[(
        "lib",
        r#"options(link: { "native": { "cc-link-flags": "-lsqlite3" } })"#,
        &[
            ("lib.mbt", "pub fn answer() -> Int { 42 }\n"),
            ("lib_test.mbt", "test { assert_eq(@lib.answer(), 42) }\n"),
        ],
    )]);

    let lib = find_pkg(&resolved, "example/native_link/lib");
    let args = executable_link_args(
        &dir,
        &resolved,
        RunMode::Test,
        lib,
        TargetKind::BlackboxTest,
    );
    assert!(
        args.iter().any(|a| a == "-lsqlite3"),
        "library test binary must retain its own cc-link-flags, got {args:?}"
    );
}

#[test]
fn legacy_package_with_cc_and_cc_flags_remains_linkable() {
    let (_dir, resolved) = resolve_module(&[(
        "legacy",
        r#"options(link: { "native": { "cc": "cc", "cc-flags": "-O1", "cc-link-flags": "-lm" } })"#,
        &[("lib.mbt", "pub fn x() -> Int { 0 }\n")],
    )]);
    let legacy = find_pkg(&resolved, "example/native_link/legacy");
    let backend = native_backend_config(Native);
    let mut out = Vec::new();
    let mut skipped = Vec::new();
    UserIntent::Build(legacy)
        .append_artifacts(
            &resolved,
            &mut out,
            &mut skipped,
            &InputDirective::default(),
            &backend,
        )
        .unwrap();
    assert_eq!(
        out,
        vec![ArtifactKey::Executable {
            package: legacy,
            target_kind: TargetKind::Source,
        }]
    );
}
