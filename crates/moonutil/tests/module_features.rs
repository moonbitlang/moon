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

use moonutil::manifest::{read_module_desc_file_in_dir, read_module_manifest};
use moonutil::package_features::{FeatureSelection, resolve_features};

#[test]
fn moon_mod_parses_features_and_optional_imports() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("moon.mod"),
        r#"name = "example/app"
version = "0.1.0"

import {
  "moonbitlang/core@0.1.0",
  optional "alice/json@1.2.0",
  optional "alice/http@0.3.0",
}

features = {
  default: ["json"],
  json: ["dep:alice/json"],
  http: ["dep:alice/http"],
  all: ["json", "http"],
}
"#,
    )
    .unwrap();

    let module = read_module_desc_file_in_dir(dir.path()).unwrap();
    assert!(!module.deps["moonbitlang/core"].is_optional());
    assert!(module.deps["alice/json"].is_optional());
    assert!(module.deps["alice/http"].is_optional());
    assert_eq!(
        module.deps["alice/json"].version().unwrap().to_string(),
        "1.2.0"
    );
    assert_eq!(module.features["default"], vec!["json"]);

    let default = resolve_features(&module.features, &module.deps, &FeatureSelection::default())
        .expect("default features should resolve");
    assert!(default.is_feature_enabled("default"));
    assert!(default.is_feature_enabled("json"));
    assert!(default.is_optional_dep_enabled("alice/json"));
    assert!(!default.is_optional_dep_enabled("alice/http"));
    assert!(default.disabled_optional_deps.contains("alice/http"));

    let resolved = resolve_features(
        &module.features,
        &module.deps,
        &FeatureSelection {
            features: vec!["all".into()],
            all_features: false,
            no_default_features: true,
        },
    )
    .unwrap();
    assert!(!resolved.is_feature_enabled("default"));
    assert!(resolved.is_optional_dep_enabled("alice/json"));
    assert!(resolved.is_optional_dep_enabled("alice/http"));

    let all = resolve_features(
        &module.features,
        &module.deps,
        &FeatureSelection {
            all_features: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(all.is_optional_dep_enabled("alice/json"));
    assert!(all.is_optional_dep_enabled("alice/http"));
}

#[test]
fn moon_mod_rejects_invalid_feature_declarations() {
    let dir = tempfile::tempdir().unwrap();
    for (features, expected) in [
        (
            r#"features = { bad: ["missing"] }"#,
            "feature `bad` references unknown feature `missing`",
        ),
        (
            r#"import { "alice/core@0.1.0" }
features = { bad: ["dep:alice/core"] }"#,
            "feature `bad` references `dep:alice/core`, but `alice/core` is not an optional dependency",
        ),
        (
            r#"features = { "dep:bad": [] }"#,
            "invalid feature name `dep:bad`",
        ),
    ] {
        std::fs::write(
            dir.path().join("moon.mod"),
            format!("name = \"example/app\"\n{features}\n"),
        )
        .unwrap();
        let err = read_module_manifest(dir.path(), false).unwrap_err();
        assert!(
            err.to_string().contains(expected),
            "expected `{expected}`, got `{err}`"
        );
    }
}
