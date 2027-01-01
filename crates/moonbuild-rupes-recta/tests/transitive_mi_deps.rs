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

#![allow(clippy::disallowed_methods)]

use moonbuild_rupes_recta::{
    BuildConfiguration, CompileConfig, DiscoveryConfig, ResolvedProject, RunMode,
    build_lower::lower_build_plan,
    build_plan::{ArtifactKey, BuildPlanConstructError, InputDirective, build_plan},
    discover_synced_project,
    model::{BackendConfig, TargetKind},
    target_layout::{ArtifactPathResolver, TargetLayout},
};
use moonutil::{
    cond_expr::OptLevel,
    manifest::read_module_desc_file_in_dir,
    resolution::{DirSyncResult, ModuleDependencyGraph, ModuleSource},
    target::TargetBackend::{self, Js, WasmGC},
};

type PackageFixture<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

fn resolve_chain(packages: &[PackageFixture<'_>]) -> (tempfile::TempDir, ResolvedProject) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("moon.mod"), "name = \"demo/chain\"\n").unwrap();
    for (path, manifest, files) in packages {
        let root = dir.path().join(path);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("moon.pkg"), manifest).unwrap();
        for (file, contents) in *files {
            std::fs::write(root.join(file), contents).unwrap();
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

fn compile_config(
    dir: &std::path::Path,
    resolved: &ResolvedProject,
    backend: TargetBackend,
    backend_config: BackendConfig,
    run_mode: RunMode,
) -> CompileConfig {
    let configuration = BuildConfiguration::new(backend, OptLevel::Debug);
    CompileConfig::new(
        configuration,
        backend_config,
        run_mode,
        ArtifactPathResolver::new(
            TargetLayout::from_resolved_project(
                dir.join("_build"),
                resolved,
                configuration,
                run_mode,
            ),
            None,
        ),
    )
}

#[test]
fn check_plan_tracks_transitive_mi_dependencies() {
    let (dir, resolved) = resolve_chain(&[
        (
            "a",
            "",
            &[(
                "a.mbt",
                "pub(all) struct T { x : Int }\npub fn make() -> T { { x: 41 } }\n",
            )],
        ),
        (
            "b",
            "import { \"demo/chain/a\" }\n",
            &[("b.mbt", "pub fn make() -> @a.T { @a.make() }\n")],
        ),
        (
            "c",
            "import { \"demo/chain/b\" }\n",
            &[("c.mbt", "pub fn get() -> Int { @b.make().x }\n")],
        ),
        ("d", "", &[("d.mbt", "pub fn unused() -> Int { 0 }\n")]),
    ]);
    let config = compile_config(dir.path(), &resolved, Js, BackendConfig::Js, RunMode::Check);
    let pkg_a = resolved
        .pkg_dirs
        .get_package_id_by_name("demo/chain/a")
        .unwrap();
    let pkg_b = resolved
        .pkg_dirs
        .get_package_id_by_name("demo/chain/b")
        .unwrap();
    let pkg_c = resolved
        .pkg_dirs
        .get_package_id_by_name("demo/chain/c")
        .unwrap();
    let pkg_d = resolved
        .pkg_dirs
        .get_package_id_by_name("demo/chain/d")
        .unwrap();

    let requested = [
        ArtifactKey::CheckMi {
            package: pkg_c,
            target_kind: TargetKind::Source,
        },
        ArtifactKey::CheckMi {
            package: pkg_d,
            target_kind: TargetKind::Source,
        },
    ];
    let plan = build_plan(
        &resolved,
        &config,
        requested.into_iter(),
        &InputDirective::default(),
        None,
        &mut Vec::new(),
    )
    .unwrap();
    let execution = lower_build_plan(&resolved, &plan, &config, &[]).unwrap();

    let mi_a = config
        .artifact_paths()
        .mi_of_build_target(&resolved.pkg_dirs, &pkg_a.build_target(TargetKind::Source));
    let mi_b = config
        .artifact_paths()
        .mi_of_build_target(&resolved.pkg_dirs, &pkg_b.build_target(TargetKind::Source));
    let mi_c = config
        .artifact_paths()
        .mi_of_build_target(&resolved.pkg_dirs, &pkg_c.build_target(TargetKind::Source));
    let mi_d = config
        .artifact_paths()
        .mi_of_build_target(&resolved.pkg_dirs, &pkg_d.build_target(TargetKind::Source));

    let check_c = execution
        .action_ids()
        .map(|id| execution.action(id))
        .find(|action| action.outputs().iter().any(|out| out == &mi_c))
        .expect("check action for c should exist");

    assert!(
        check_c.inputs().iter().any(|input| input == &mi_b),
        "Check(c) must observe direct dependency b.mi"
    );
    assert!(
        check_c.inputs().iter().any(|input| input == &mi_a),
        "Check(c) must observe transitive dependency a.mi so field renames in a invalidate c"
    );
    assert!(
        !check_c.inputs().iter().any(|input| input == &mi_d),
        "Check(c) must not observe unrelated d.mi"
    );
}

#[test]
fn build_plan_tracks_transitive_mi_dependencies_without_extra_core_ir() {
    let (dir, resolved) = resolve_chain(&[
        (
            "a",
            "",
            &[(
                "a.mbt",
                "pub(all) struct T { x : Int }\npub fn make() -> T { { x: 41 } }\n",
            )],
        ),
        (
            "b",
            "import { \"demo/chain/a\" }\n",
            &[("b.mbt", "pub fn id(v : @a.T) -> @a.T { v }\n")],
        ),
        (
            "c",
            "import { \"demo/chain/b\" }\n",
            &[("c.mbt", "pub fn get(v : @b.T) -> Int { v.x }\n")],
        ),
    ]);
    let config = compile_config(dir.path(), &resolved, Js, BackendConfig::Js, RunMode::Build);
    let pkg_a = resolved
        .pkg_dirs
        .get_package_id_by_name("demo/chain/a")
        .unwrap();
    let pkg_b = resolved
        .pkg_dirs
        .get_package_id_by_name("demo/chain/b")
        .unwrap();
    let pkg_c = resolved
        .pkg_dirs
        .get_package_id_by_name("demo/chain/c")
        .unwrap();

    let requested = [ArtifactKey::CoreIr {
        package: pkg_c,
        target_kind: TargetKind::Source,
    }];
    let plan = build_plan(
        &resolved,
        &config,
        requested.into_iter(),
        &InputDirective::default(),
        None,
        &mut Vec::new(),
    )
    .unwrap();
    let execution = lower_build_plan(&resolved, &plan, &config, &[]).unwrap();

    let mi_a = config
        .artifact_paths()
        .mi_of_build_target(&resolved.pkg_dirs, &pkg_a.build_target(TargetKind::Source));
    let core_a = config
        .artifact_paths()
        .core_of_build_target(&resolved.pkg_dirs, &pkg_a.build_target(TargetKind::Source));
    let mi_b = config
        .artifact_paths()
        .mi_of_build_target(&resolved.pkg_dirs, &pkg_b.build_target(TargetKind::Source));
    let core_b = config
        .artifact_paths()
        .core_of_build_target(&resolved.pkg_dirs, &pkg_b.build_target(TargetKind::Source));
    let core_c = config
        .artifact_paths()
        .core_of_build_target(&resolved.pkg_dirs, &pkg_c.build_target(TargetKind::Source));

    let build_c = execution
        .action_ids()
        .map(|id| execution.action(id))
        .find(|action| action.outputs().iter().any(|out| out == &core_c))
        .expect("build action for c should exist");

    assert!(build_c.inputs().iter().any(|input| input == &mi_b));
    assert!(build_c.inputs().iter().any(|input| input == &core_b));
    assert!(
        build_c.inputs().iter().any(|input| input == &mi_a),
        "BuildCore(c) must observe transitive dependency a.mi"
    );
    assert!(
        !build_c.inputs().iter().any(|input| input == &core_a),
        "BuildCore(c) should not require transitive a.core"
    );
}

#[test]
fn check_plan_tracks_transitive_mi_across_diamond_and_blackbox_test() {
    let (dir, resolved) = resolve_chain(&[
        ("a", "", &[("a.mbt", "pub(all) struct T { x : Int }\n")]),
        (
            "b1",
            "import { \"demo/chain/a\" }\n",
            &[("b1.mbt", "pub fn f(v : @a.T) -> @a.T { v }\n")],
        ),
        (
            "b2",
            "import { \"demo/chain/a\" }\n",
            &[("b2.mbt", "pub fn g(v : @a.T) -> @a.T { v }\n")],
        ),
        (
            "c",
            "import { \"demo/chain/b1\", \"demo/chain/b2\" }\n",
            &[
                ("c.mbt", "pub fn h() -> Int { 1 }\n"),
                ("c_test.mbt", "test { inspect(@c.h()) }\n"),
            ],
        ),
    ]);
    let config = compile_config(dir.path(), &resolved, Js, BackendConfig::Js, RunMode::Check);
    let pkg_a = resolved
        .pkg_dirs
        .get_package_id_by_name("demo/chain/a")
        .unwrap();
    let pkg_c = resolved
        .pkg_dirs
        .get_package_id_by_name("demo/chain/c")
        .unwrap();

    let requested = [ArtifactKey::CheckMi {
        package: pkg_c,
        target_kind: TargetKind::BlackboxTest,
    }];
    let plan = build_plan(
        &resolved,
        &config,
        requested.into_iter(),
        &InputDirective::default(),
        None,
        &mut Vec::new(),
    )
    .unwrap();
    let execution = lower_build_plan(&resolved, &plan, &config, &[]).unwrap();

    let mi_a = config
        .artifact_paths()
        .mi_of_build_target(&resolved.pkg_dirs, &pkg_a.build_target(TargetKind::Source));
    let mi_c_bb = config.artifact_paths().mi_of_build_target(
        &resolved.pkg_dirs,
        &pkg_c.build_target(TargetKind::BlackboxTest),
    );

    let check_c_bb = execution
        .action_ids()
        .map(|id| execution.action(id))
        .find(|action| action.outputs().iter().any(|out| out == &mi_c_bb))
        .expect("blackbox check action for c should exist");

    assert!(
        check_c_bb.inputs().iter().any(|input| input == &mi_a),
        "Blackbox test check for c must observe transitive dependency a.mi"
    );
}

#[test]
fn check_plan_preserves_direct_backend_incompatibility_error() {
    let (dir, resolved) = resolve_chain(&[
        (
            "a",
            "options(\n  \"supported-targets\": \"js\",\n)\n",
            &[("a.mbt", "pub fn x() -> Int { 1 }\n")],
        ),
        (
            "b",
            "import { \"demo/chain/a\" }\n",
            &[("b.mbt", "pub fn y() -> Int { @a.x() }\n")],
        ),
        (
            "c",
            "import { \"demo/chain/b\" }\n",
            &[("c.mbt", "pub fn z() -> Int { @b.y() }\n")],
        ),
    ]);
    let config = compile_config(
        dir.path(),
        &resolved,
        WasmGC,
        BackendConfig::WasmGc { use_wat: false },
        RunMode::Check,
    );
    let pkg_c = resolved
        .pkg_dirs
        .get_package_id_by_name("demo/chain/c")
        .unwrap();
    let requested = [ArtifactKey::CheckMi {
        package: pkg_c,
        target_kind: TargetKind::Source,
    }];
    let err = match build_plan(
        &resolved,
        &config,
        requested.into_iter(),
        &InputDirective::default(),
        None,
        &mut Vec::new(),
    ) {
        Ok(_) => panic!("expected BackendIncompatibleDependency error"),
        Err(err) => err,
    };
    match err {
        BuildPlanConstructError::BackendIncompatibleDependency {
            importer,
            dependency,
            ..
        } => {
            assert_eq!(importer, "demo/chain/c");
            assert_eq!(dependency, "demo/chain/b");
        }
        other => panic!("expected BackendIncompatibleDependency(c -> b), got {other:?}"),
    }
}
