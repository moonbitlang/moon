use super::*;

#[test]
fn test_conditional_imports_cli_planning() {
    let dir = TestDir::new("conditional_imports/fixture");
    // Compiler and formatter support for #cfg in moon.pkg is delivered by the
    // toolchain. Exercise Moon's multi-backend pipeline without invoking them.
    for args in [
        vec!["build", "--target", "all", "--dry-run"],
        vec!["check", "--target", "all", "--dry-run"],
        vec!["test", "app", "--target", "all", "--dry-run"],
        vec!["run", "main", "--target", "native", "--dry-run"],
        vec!["tree", "--package"],
    ] {
        moon_cmd(&dir).args(args).assert().success().stderr_eq("");
    }
}

#[test]
fn missing_import_points_to_the_active_declaration() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"demo/ranges\"\n").unwrap();
    std::fs::write(dir.join("lib.mbt"), "pub fn answer() -> Int { 42 }\n").unwrap();
    let manifest = dir.join("moon.pkg");
    std::fs::write(
        &manifest,
        "#cfg(target = \"native\")\r\nimport { \"demo/ranges/猫\" @one }\r\n\
         #cfg(target = \"js\")\r\nimport {\r\n  \"demo/ranges/猫\" @two\r\n}\r\n",
    )
    .unwrap();

    for (target, loc) in [("native", "2:10-2:25"), ("js", "5:3-5:18")] {
        let output = moon_cmd(&dir)
            .args(["check", "--target", target, "--json"])
            .assert()
            .code(1)
            .stderr_eq("");
        let report: serde_json::Value =
            serde_json::from_slice(&output.get_output().stdout).unwrap();
        assert_eq!(report["summary"]["diagnostic_errors"], 1);
        assert_eq!(report["messages"], serde_json::json!([]));
        let diagnostics = report["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1, "{report}");
        let diagnostic = &diagnostics[0];
        assert_eq!(diagnostic["level"], "error");
        assert_eq!(diagnostic["error_code"], 4192);
        assert_eq!(diagnostic["loc"], loc);
        assert_eq!(
            dunce::simplified(Path::new(diagnostic["path"].as_str().unwrap())),
            dunce::canonicalize(&manifest).unwrap()
        );
        assert!(
            diagnostic["message"]
                .as_str()
                .unwrap()
                .contains("demo/ranges/猫")
        );
    }

    moon_cmd(&dir)
        .args(["check", "--target", "wasm-gc", "--quiet"])
        .assert()
        .success()
        .stderr_eq("");
}

#[test]
fn alias_conflicts_keep_active_declarations_and_other_graph_errors() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"demo/alias\"\n").unwrap();
    for pkg in ["a", "b", "c", "a/internal/hidden"] {
        let path = dir.join(pkg);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("moon.pkg"), "").unwrap();
    }
    std::fs::write(
        dir.join("moon.pkg"),
        r#"#cfg(target = "js")
import { "demo/alias/b" @x }
#cfg(target = "native")
import {
  "demo/alias/a" @x,
  "demo/alias/b" @x,
  "demo/alias/c" @x,
  "demo/alias/a/internal/hidden",
  "demo/alias" @_,
}
"#,
    )
    .unwrap();
    moon_cmd(&dir)
        .args(["check", "--target", "js", "--dry-run"])
        .assert()
        .success();

    // The import cycle remains a Moon message. The diagnostic limit applies to
    // both alias conflicts and to the forbidden import inherited by test targets.
    for limit in [3, 1] {
        let output = moon_cmd(&dir)
            .args([
                "check",
                "--target",
                "native",
                "--json",
                "--diagnostic-limit",
            ])
            .arg(limit.to_string())
            .assert()
            .code(1)
            .stderr_eq("");
        let report: serde_json::Value =
            serde_json::from_slice(&output.get_output().stdout).unwrap();
        assert_eq!(report["summary"]["diagnostic_errors"], 3, "{report}");
        assert_eq!(report["summary"]["moon_errors"], 1);
        assert_eq!(
            report["summary"]["hidden_diagnostic_errors"]
                .as_u64()
                .unwrap_or(0),
            3 - limit
        );
        let diagnostics = report["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), limit as usize);
        if limit == 3 {
            let mut locations = diagnostics
                .iter()
                .map(|d| (d["loc"].as_str().unwrap(), d["children"][0]["loc"].as_str()))
                .collect::<Vec<_>>();
            locations.sort_unstable();
            assert_eq!(
                locations,
                [
                    ("6:18-6:20", Some("5:18-5:20")),
                    ("7:18-7:20", Some("5:18-5:20")),
                    ("8:3-8:33", None),
                ]
            );
        }
        assert!(
            report["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|message| message["message"]
                    .as_str()
                    .unwrap()
                    .contains("Import loop detected"))
        );
    }
}

#[test]
fn forbidden_blackbox_import_points_to_the_active_path_after_alias_replacement() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"demo/app\"\n").unwrap();
    let hidden = dir.join("other/internal/app");
    std::fs::create_dir_all(&hidden).unwrap();
    std::fs::write(hidden.join("moon.pkg"), "").unwrap();
    let manifest = dir.join("moon.pkg");
    std::fs::write(
        &manifest,
        r#"#cfg(target = "js")
import { "demo/app/other/internal/app" } for "test"
#cfg(target = "native")
import {
  "demo/app/other/internal/app" @app,
} for "test"
"#,
    )
    .unwrap();

    // Both declarations collide with the blackbox target's implicit @app.
    // The replacement changes the alias but the forbidden path is still written.
    for (target, loc) in [("js", "2:10-2:39"), ("native", "5:3-5:32")] {
        let output = moon_cmd(&dir)
            .args([
                "check",
                "--target",
                target,
                "--output-json",
                "--warn-list=-29",
            ])
            .assert()
            .code(1)
            .stderr_eq("");
        let diagnostic: serde_json::Value =
            serde_json::from_slice(&output.get_output().stdout).unwrap();
        assert_eq!(diagnostic["error_code"], 4192);
        assert_eq!(diagnostic["level"], "error");
        assert_eq!(diagnostic["loc"], loc);
        assert_eq!(
            dunce::simplified(Path::new(diagnostic["path"].as_str().unwrap())),
            dunce::canonicalize(&manifest).unwrap()
        );
    }
}

#[test]
fn test_conditional_import_errors_only_fail_requested_backends() {
    let dir = TestDir::new("conditional_imports/fixture");
    for (broken, valid) in [("js", "native"), ("native", "js")] {
        std::fs::write(
            dir.join("app/moon.pkg"),
            format!(
                r#"supported_targets = "all"
#cfg(target = "{broken}")
import {{ "example/conditional/missing" }}
"#
            ),
        )
        .unwrap();

        for args in [
            vec!["check", "--target", valid, "--dry-run"],
            vec!["tree", "--package", "--target", valid],
        ] {
            moon_cmd(&dir).args(args).assert().success().stderr_eq("");
        }

        for args in [
            vec!["check", "--target", broken, "--dry-run"],
            vec!["check", "--target", "js,native", "--dry-run"],
            vec!["check", "--target", "native,js", "--dry-run"],
            vec!["tree", "--package", "--target", broken],
        ] {
            moon_cmd(&dir)
                .args(args)
                .assert()
                .failure()
                .stderr_eq(snapbox::str![[r#"
...
[..]Cannot find import 'example/conditional/missing' in example/conditional/app[..]
...
"#]]);
        }
    }
}

#[test]
fn test_implicit_backends_follow_selected_workspace_packages() {
    let dir = TestDir::new("workspace_conflicting_preferred_targets.in");
    std::fs::write(
        dir.join("js_preferred/src/lib/moon.pkg"),
        r#"supported_targets = "all"
#cfg(target = "js")
import { "missing/conditional/package" }
"#,
    )
    .unwrap();

    for command in ["build", "check", "test", "bench"] {
        moon_cmd(&dir)
            .args([command, "native_preferred/src/lib", "--dry-run"])
            .assert()
            .success()
            .stderr_eq("");
    }
    moon_cmd(&dir)
        .args(["check", "--dry-run"])
        .assert()
        .failure()
        .stderr_eq(snapbox::str![[r#"
...
[..]Cannot find import 'missing/conditional/package' in [..]
...
"#]]);
}

#[test]
fn test_conditional_import_support_error_describes_active_graph() {
    let dir = Fixture::readonly("conditional_imports/backend_support");

    // Each active graph has a nonempty backend intersection, but neither
    // supports its own backend. Do not suggest the other backend as a fix.
    for (backend, target) in [("js", "Js"), ("native", "Native")] {
        moon_cmd(&dir)
            .args(["check", "main", "--target", backend, "--dry-run"])
            .assert()
            .failure()
            .stderr_eq(format!(
                "Error: failed to run check for target {target}

Caused by:
    0: Failed to calculate build plan
    1: Failed to build a build plan for the modules
    2: Selected backend '{backend}' is incompatible with the dependency graph. 'example/conditional/main' requires 'example/conditional/app' whose active dependency graph does not support this backend. Dependency path: example/conditional/main -> example/conditional/app
"
            ));
    }
    // Both imports are inactive for WasmGC, so the same transitive dependency
    // is valid there. Unsupported targets elsewhere in the graph do not fail it.
    moon_cmd(&dir)
        .args(["check", "main", "--target", "wasm-gc", "--dry-run"])
        .assert()
        .success()
        .stderr_eq("");
}

#[test]
fn test_conditional_import_warnings_only_report_for_selected_backend() {
    let dir = TestDir::new("conditional_imports/fixture");
    std::fs::write(
        dir.join("app/moon.pkg"),
        r#"
supported_targets = "all"
#cfg(target = "native")
import { "example/conditional/native" }
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("native/moon.pkg"),
        "supported_targets = \"native\"\npkgtype(kind: \"executable\")\n",
    )
    .unwrap();

    moon_cmd(&dir)
        .args(["check", "app", "--target", "js", "--dry-run"])
        .assert()
        .success()
        .stderr_eq("");
    moon_cmd(&dir)
        .args(["check", "app", "--target", "native", "--dry-run"])
        .assert()
        .success()
        .stderr_eq(snapbox::str![[r#"
Warning: Package `example/conditional/app` depends on executable package `example/conditional/native` via `import` in package directory "[..]/app". This dependency will become an error in a future release. Move reusable APIs into a library package and keep executable packages as entrypoints.

"#]]);
}

#[test]
fn test_unconditional_import_warning_is_not_repeated_for_each_backend() {
    let dir = TestDir::new("conditional_imports/fixture");
    std::fs::write(
        dir.join("app/moon.pkg"),
        "supported_targets = \"all\"\nimport { \"example/conditional/main\" }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main/moon.pkg"),
        "supported_targets = \"all\"\npkgtype(kind: \"executable\")\n",
    )
    .unwrap();

    moon_cmd(&dir)
        .args(["check", "app", "--target", "all", "--dry-run"])
        .assert()
        .success()
        .stderr_eq(snapbox::str![[r#"
Warning: Package `example/conditional/app` depends on executable package `example/conditional/main` via `import` in package directory "[..]/app". This dependency will become an error in a future release. Move reusable APIs into a library package and keep executable packages as entrypoints.

"#]]);
}

#[test]
fn test_package_graph_export_is_written_per_backend() {
    let dir = TestDir::new("conditional_imports/fixture");
    moon_cmd(&dir)
        .args([
            "-Z",
            "rr_export_package_graph",
            "check",
            "--target",
            "js,native",
            "--dry-run",
        ])
        .assert()
        .success();

    let graph = |backend: &str| {
        std::fs::read_to_string(dir.join(format!("_build/package_graph.{backend}.dot"))).unwrap()
    };
    // Each requested backend keeps its own graph instead of overwriting one file.
    assert_ne!(graph("js"), graph("native"));
}

#[test]
fn test_package_tree_shows_selected_backend_imports() {
    let dir = TestDir::new("conditional_imports/fixture");
    for package in ["native", "native_test"] {
        std::fs::write(
            dir.join(format!("{package}/moon.pkg")),
            "supported_targets = \"native+llvm\"\n",
        )
        .unwrap();
    }
    for backend in ["native", "llvm"] {
        moon_cmd(&dir)
            .args(["tree", "--package", "--target", backend])
            .assert()
            .success()
            .stdout_eq(snapbox::str![[r#"
[..] [app]:
└─ platform -> [..] [native]
...
"#]]);
    }
    moon_cmd(&dir)
        .args(["tree", "--package", "--target", "js"])
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
[..] [app]:
└─ platform -> [..] [portable]
...
"#]]);
}
