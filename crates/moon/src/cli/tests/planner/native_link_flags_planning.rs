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

use std::path::Path;

use super::fixture::{
    GraphAction, PlanningFixture, graph_actions, parse_bench_command, parse_build_command,
    parse_run_command, parse_test_command, planned_requested_artifacts,
};

const EXPECTED_TRANSITIVE_FLAGS: &[&str] = &[
    "-Wl,--start-group",
    "-la",
    "-lb",
    "-Wl,--end-group",
    "-la",
    "-lsqlite3",
    "-pthread",
];

fn executable_link_actions(actions: &[GraphAction]) -> Vec<&GraphAction> {
    actions
        .iter()
        .filter(|action| action.outputs.iter().any(|output| output.ends_with(".exe")))
        .collect()
}

fn assert_link_action_flags(
    action: &GraphAction,
    expected_flags: &[&str],
    forbidden_flags: &[&str],
) {
    let args = shlex::split(&action.command)
        .unwrap_or_else(|| panic!("link command should parse: {}", action.command));
    let flag_pos = args
        .windows(expected_flags.len())
        .position(|window| {
            window
                .iter()
                .map(String::as_str)
                .eq(expected_flags.iter().copied())
        })
        .unwrap_or_else(|| panic!("expected contiguous link flags {expected_flags:?} in {args:?}"));
    let input_end = args
        .iter()
        .position(|arg| arg == "/link")
        .unwrap_or(args.len());
    let last_input_pos = args[..input_end]
        .iter()
        .enumerate()
        .filter(|(_, arg)| {
            let path = Path::new(arg);
            !arg.starts_with('-')
                && !arg.ends_with("libbacktrace.a")
                && matches!(
                    path.extension().and_then(|ext| ext.to_str()),
                    Some("o" | "obj" | "a" | "lib")
                )
        })
        .map(|(index, _)| index)
        .max()
        .unwrap_or_else(|| panic!("expected object/archive inputs in {args:?}"));
    assert!(
        flag_pos > last_input_pos,
        "transitive native-link-flags at index {flag_pos} must follow objects/archives (last at {last_input_pos}) in {args:?}"
    );
    for forbidden in forbidden_flags {
        assert!(
            !args.iter().any(|arg| arg == forbidden),
            "forbidden flag `{forbidden}` leaked into {args:?}"
        );
    }
}

#[test]
fn native_link_flags_libraries_do_not_produce_executables() {
    let fixture =
        PlanningFixture::with_core_dependency("native_link_flags").expect("fixture should resolve");

    // Default build requests only the executable package, not libraries that
    // declare `native-link-flags`.
    for target in ["native", "llvm"] {
        let (cli, cmd) = parse_build_command(&["build", "--dry-run", "--target", target]);
        let requested = planned_requested_artifacts(
            fixture
                .plan_build_graph_with_cli(&cli, &cmd)
                .expect("default build should plan"),
        );
        assert_eq!(
            requested,
            ["username/native_link_flags/app_exe executable"],
            "libraries declaring native-link-flags must stay libraries on {target}"
        );
    }

    // Explicitly building `lib_sqlite` or `unrelated_lib` must produce only
    // `.core` artifacts and zero executable link actions.
    for package in [
        "username/native_link_flags/lib_sqlite",
        "username/native_link_flags/unrelated_lib",
    ] {
        let (cli, cmd) = parse_build_command(&[
            "build",
            "--dry-run",
            "--target",
            "native",
            "--package",
            package,
        ]);
        let requested = planned_requested_artifacts(
            fixture
                .plan_build_graph_with_cli(&cli, &cmd)
                .expect("library build should plan"),
        );
        assert_eq!(requested, [format!("{package} core")]);

        let graph = fixture
            .plan_build_with_cli(&cli, &cmd)
            .expect("library build graph should dump");
        let actions = graph_actions(&graph);
        assert!(
            executable_link_actions(&actions).is_empty(),
            "library `{package}` must not schedule any executable link action:\n{graph}"
        );
    }
}

#[test]
fn native_link_flags_propagate_to_build_run_test_and_bench() {
    let fixture =
        PlanningFixture::with_core_dependency("native_link_flags").expect("fixture should resolve");

    // `moon build` on native and llvm propagates transitive library flags to
    // `app_exe` in dependent-before-dependency order after archives, keeps
    // `cc-flags` package-local, and excludes `unrelated_lib`.
    for target in ["native", "llvm"] {
        let (cli, cmd) =
            parse_build_command(&["build", "--dry-run", "--sort-input", "--target", target]);
        let graph = fixture
            .plan_build_with_cli(&cli, &cmd)
            .expect("app_exe build should plan");
        let actions = graph_actions(&graph);
        let links = executable_link_actions(&actions);
        assert_eq!(
            links.len(),
            1,
            "only app_exe should link an executable on {target}:\n{graph}"
        );
        assert!(
            links[0]
                .outputs
                .iter()
                .any(|out| out.ends_with("/app_exe.exe"))
        );
        assert_link_action_flags(links[0], EXPECTED_TRANSITIVE_FLAGS, &["-lunrelated"]);

        // Package-local `cc-flags` on `app_exe` must not leak into C stub builds.
        for stub_action in actions.iter().filter(|action| {
            action
                .inputs
                .iter()
                .any(|input| input.ends_with("sqlite_stub.c") || input.ends_with("mid_stub.c"))
        }) {
            assert!(
                !stub_action.command.contains("-DAPP_CC_LOCAL"),
                "app_exe cc-flags leaked into C stub compile: {}",
                stub_action.command
            );
        }
    }

    // `moon run app_exe` receives the exact same transitive flags.
    let (cli, cmd) = parse_run_command(&[
        "run",
        "app_exe",
        "--dry-run",
        "--sort-input",
        "--target",
        "native",
    ]);
    let run_graph = fixture
        .plan_run_with_cli(&cli, &cmd)
        .expect("app_exe run should plan");
    let run_actions = graph_actions(&run_graph);
    let run_links = executable_link_actions(&run_actions);
    assert_eq!(run_links.len(), 1, "run should link only app_exe");
    assert_link_action_flags(run_links[0], EXPECTED_TRANSITIVE_FLAGS, &["-lunrelated"]);

    // `moon test` and `moon bench` on `test_harness` receive transitive flags
    // in exact order and multiplicity without `unrelated_lib` or `app_exe` `cc-flags`.
    let (cli, cmd) = parse_test_command(&[
        "test",
        "--dry-run",
        "--sort-input",
        "--target",
        "native",
        "--package",
        "username/native_link_flags/test_harness",
    ]);
    let test_graph = fixture
        .plan_test_with_cli(&cli, &cmd)
        .expect("test_harness test should plan");
    let test_actions = graph_actions(&test_graph);
    let test_links = executable_link_actions(&test_actions);
    assert!(
        !test_links.is_empty(),
        "test_harness should link at least one test executable"
    );
    for link in test_links {
        assert_link_action_flags(
            link,
            EXPECTED_TRANSITIVE_FLAGS,
            &["-lunrelated", "-DAPP_CC_LOCAL"],
        );
    }

    let (cli, cmd) = parse_bench_command(&[
        "bench",
        "--dry-run",
        "--sort-input",
        "--target",
        "native",
        "--package",
        "username/native_link_flags/test_harness",
    ]);
    let bench_graph = fixture
        .plan_bench_with_cli(&cli, &cmd)
        .expect("test_harness bench should plan");
    let bench_actions = graph_actions(&bench_graph);
    let bench_links = executable_link_actions(&bench_actions);
    assert!(
        !bench_links.is_empty(),
        "test_harness should link at least one bench executable"
    );
    for link in bench_links {
        assert_link_action_flags(
            link,
            EXPECTED_TRANSITIVE_FLAGS,
            &["-lunrelated", "-DAPP_CC_LOCAL"],
        );
    }

    // Testing `lib_sqlite` itself includes its own `native-link-flags` once per
    // test executable (never duplicated for blackbox test + Source target).
    let (cli, cmd) = parse_test_command(&[
        "test",
        "--dry-run",
        "--sort-input",
        "--target",
        "native",
        "--package",
        "username/native_link_flags/lib_sqlite",
    ]);
    let lib_test_graph = fixture
        .plan_test_with_cli(&cli, &cmd)
        .expect("lib_sqlite test should plan");
    let lib_test_actions = graph_actions(&lib_test_graph);
    let lib_test_links = executable_link_actions(&lib_test_actions);
    assert!(
        !lib_test_links.is_empty(),
        "lib_sqlite should link at least one test executable"
    );
    for link in lib_test_links {
        let args = shlex::split(&link.command).expect("link command should parse");
        assert_eq!(
            args.iter()
                .filter(|arg| arg.as_str() == "-lsqlite3")
                .count(),
            1,
            "lib_sqlite's own flags must not be duplicated in {args:?}"
        );
        assert_link_action_flags(
            link,
            &["-lsqlite3", "-pthread"],
            &["-lunrelated", "-la", "-DAPP_CC_LOCAL"],
        );
    }
}
