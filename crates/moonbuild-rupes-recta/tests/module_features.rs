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
// either express or implied. See the License for the specific language
// limitations under the License.
//
// For inquiries, you can contact us via e-mail at jichuruanjian@idea.edu.cn.

#![allow(clippy::disallowed_methods)] // These tests exercise manifest discovery.

use std::sync::Arc;

use moonbuild_rupes_recta::{DiscoveryConfig, discover_synced_project, model::TargetKind};
use moonutil::{
    manifest::read_module_desc_file_in_dir,
    package_features::FeatureSelection,
    resolution::{DependencyEdge, DirSyncResult, ModuleDependencyGraph, ModuleSource},
    target::TargetBackend::Js,
};

fn project(selection: &FeatureSelection) -> anyhow::Result<moonbuild_rupes_recta::ResolvedProject> {
    let dir = tempfile::tempdir()?;
    let app_dir = dir.path().join("app");
    let optional_dir = dir.path().join("optional");
    std::fs::create_dir_all(app_dir.join("lib"))?;
    std::fs::create_dir_all(optional_dir.join("lib"))?;
    std::fs::write(
        app_dir.join("moon.mod"),
        r#"name = "example/app"
version = "0.1.0"
import {
  optional "example/optional@0.1.0",
}
features = {
  default: ["opt"],
  opt: ["dep:example/optional"],
}
"#,
    )?;
    std::fs::write(
        app_dir.join("moon.pkg"),
        r#"import { "example/optional/lib" }
"#,
    )?;
    std::fs::write(
        optional_dir.join("moon.mod"),
        "name = \"example/optional\"\nversion = \"0.1.0\"\n",
    )?;
    std::fs::write(optional_dir.join("moon.pkg"), "")?;
    std::fs::write(optional_dir.join("lib/moon.pkg"), "")?;

    let app = read_module_desc_file_in_dir(&app_dir)?;
    let optional = read_module_desc_file_in_dir(&optional_dir)?;
    let app_source = ModuleSource::from_local_module(&app, &app_dir)?;
    let optional_source = ModuleSource::from_local_module(&optional, &optional_dir)?;
    let (module_graph, app_id) = ModuleDependencyGraph::only_one_module(app_source, app);
    let mut module_graph = module_graph;
    let optional_id = module_graph.add_module(optional_source, Arc::new(optional));
    module_graph.add_dependency(
        app_id,
        optional_id,
        &DependencyEdge {
            name: "example/optional".into(),
        },
    );
    module_graph.apply_feature_selection(selection)?;

    let mut module_dirs = DirSyncResult::new();
    module_dirs.insert(app_id, app_dir);
    module_dirs.insert(optional_id, optional_dir);
    let discovered = discover_synced_project(
        &DiscoveryConfig::default(),
        (module_graph, module_dirs),
        &mut Vec::new(),
    )?;
    discovered
        .resolve_packages(&[Js])
        .into_result()
        .map_err(Into::into)
}

#[test]
fn disabled_optional_dependency_imports_are_skipped() {
    let resolved = project(&FeatureSelection {
        no_default_features: true,
        ..Default::default()
    })
    .expect("disabled optional imports should resolve without the dependency package");
    let app = resolved
        .pkg_dirs
        .get_package_id_by_name("example/app")
        .unwrap();
    let optional = resolved
        .pkg_dirs
        .get_package_id_by_name("example/optional/lib")
        .unwrap();
    assert!(!resolved.package_relations[&Js].dep_graph.contains_edge(
        app.build_target(TargetKind::Source),
        optional.build_target(TargetKind::Source)
    ));
}

#[test]
fn enabled_optional_dependency_imports_resolve() {
    let resolved = project(&FeatureSelection::default())
        .expect("default features should enable the optional dependency");
    let app = resolved
        .pkg_dirs
        .get_package_id_by_name("example/app")
        .unwrap();
    let optional = resolved
        .pkg_dirs
        .get_package_id_by_name("example/optional/lib")
        .unwrap();
    assert!(resolved.package_relations[&Js].dep_graph.contains_edge(
        app.build_target(TargetKind::Source),
        optional.build_target(TargetKind::Source)
    ));
}

#[test]
fn disabled_optional_dependency_can_be_enabled_by_name() {
    let resolved = project(&FeatureSelection {
        features: vec!["opt".into()],
        no_default_features: true,
        all_features: false,
    })
    .expect("explicit feature should enable the optional dependency");
    assert!(
        resolved
            .pkg_dirs
            .get_package_id_by_name("example/optional/lib")
            .is_some()
    );
}
