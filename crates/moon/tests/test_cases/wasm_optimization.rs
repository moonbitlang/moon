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

use super::*;

#[test]
fn release_wasm_skips_binaryen_inlining_and_local_coalescing() {
    let dir = Fixture::readonly("wasm_module_name/versioned");
    for command in ["build", "test"] {
        let output = get_stdout(
            &dir,
            [command, "--release", "--target", "wasm", "--dry-run"],
        );
        let optimizers: Vec<_> = output
            .lines()
            .filter(|line| line.starts_with("moon-wasm-opt "))
            .collect();
        assert!(!optimizers.is_empty(), "{output}");
        for line in optimizers {
            let flags: Vec<_> = shlex::split(line)
                .unwrap()
                .into_iter()
                .filter(|arg| arg.starts_with("-O") || arg.starts_with("--skip-pass"))
                .collect();
            assert_eq!(
                flags,
                [
                    "-O2",
                    "--skip-pass=inlining-optimizing",
                    "--skip-pass=coalesce-locals",
                ],
                "{line}"
            );
        }
    }
}

#[test]
fn release_wasm_optimizes_the_linked_binary() {
    let dir = Fixture::readonly("wasm_module_name/versioned");
    for (separate, linker) in [("0", "moonc link-core"), ("1", "moonc wasm-ld")] {
        let output = get_stdout_with_envs(
            &dir,
            ["build", "--release", "--target", "wasm", "--dry-run"],
            [("MOON_SEPARATE_COMPILATION", separate)],
        );
        // Only a finished module can be optimized. Both linkers must feed the
        // optimizer, and the optimizer alone writes the public artifact path.
        let commands: Vec<_> = output.lines().collect();
        let [.., link, optimize] = commands.as_slice() else {
            panic!("missing Wasm link and optimization: {output}");
        };
        assert!(link.starts_with(linker), "{link}");
        assert!(optimize.starts_with("moon-wasm-opt "), "{optimize}");
        let link = shlex::split(link).unwrap();
        let optimize = shlex::split(optimize).unwrap();
        let linked = &link.windows(2).find(|args| args[0] == "-o").unwrap()[1];
        let executable = &optimize.windows(2).find(|args| args[0] == "-o").unwrap()[1];
        assert!(optimize.contains(linked));
        assert_ne!(linked, executable);
        assert!(executable.ends_with("/wasm/release/build/app/app.wasm"));
    }
}

#[test]
fn release_wasm_test_drivers_run_after_optimization() {
    // The test driver uses exception tags even when every test succeeds.
    let dir = Fixture::readonly("wasm_module_name/versioned");
    assert_eq!(
        get_stdout(
            &dir,
            ["test", "--release", "--target", "wasm", "--output-wat"]
        ),
        "Total tests: 2, passed: 2, failed: 0.\n"
    );
    assert!(
        dir.target_dir()
            .unwrap()
            .join("wasm/release/test/app/app.internal_test.wat")
            .is_file()
    );
}

#[test]
fn explicit_wide_arithmetic_keeps_the_linkers_instructions() {
    // Multiplying BigInts makes moonc use the requested wide multiply.
    let dir = Fixture::copied("wasm_module_name/versioned");
    std::fs::write(
        dir.join("app/main.mbt"),
        "fn main { println(123456789012345678901234567890N * 23456789012345678901234567890N) }\n",
    )
    .unwrap();
    for (file, option) in [
        (
            "app/moon.pkg",
            r#"options(link: {"wasm": {"flags": ["-wide-arithmetic"]}})"#,
        ),
        ("moon.mod", r#"options("link-flags": ["-wide-arithmetic"])"#),
    ] {
        let path = dir.join(file);
        let original = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{original}\n{option}\n")).unwrap();
        get_stdout(
            &dir,
            ["build", "--release", "--target", "wasm", "--output-wat"],
        );
        let wat =
            std::fs::read_to_string(dir.join("_build/wasm/release/build/app/app.wat")).unwrap();
        assert!(wat.contains("i64.mul_wide_u"), "{file}");
        std::fs::write(path, original).unwrap();
    }
}

#[test]
fn moon_wasm_opt_zero_skips_optimization_in_release_plans() {
    let dir = Fixture::readonly("wasm_module_name/versioned");
    for (separate, linker) in [("0", "moonc link-core"), ("1", "moonc wasm-ld")] {
        for command in ["build", "test"] {
            let output = get_stdout_with_envs(
                &dir,
                [command, "--release", "--target", "wasm", "--dry-run"],
                [
                    ("MOON_SEPARATE_COMPILATION", separate),
                    ("MOON_WASM_OPT", "0"),
                ],
            );
            assert!(!output.contains("moon-wasm-opt"), "{command}: {output}");
            assert!(!output.contains(".unoptimized.wasm"), "{command}: {output}");
            if command == "build" {
                let link = output
                    .lines()
                    .last()
                    .expect("release build should include a link command");
                assert!(link.starts_with(linker), "{link}");
                let args = shlex::split(link).unwrap();
                let executable = &args.windows(2).find(|pair| pair[0] == "-o").unwrap()[1];
                assert!(
                    executable.ends_with("/wasm/release/build/app/app.wasm"),
                    "{link}"
                );
            }
        }
    }

    // Values other than `0` keep release optimization enabled, and do not enable it for debug.
    let release_enabled = get_stdout_with_envs(
        &dir,
        ["build", "--release", "--target", "wasm", "--dry-run"],
        [("MOON_WASM_OPT", "1")],
    );
    assert!(
        release_enabled
            .lines()
            .any(|line| line.starts_with("moon-wasm-opt ")),
        "{release_enabled}"
    );
    let debug_output = get_stdout_with_envs(
        &dir,
        ["build", "--target", "wasm", "--dry-run"],
        [("MOON_WASM_OPT", "1")],
    );
    assert!(!debug_output.contains("moon-wasm-opt"), "{debug_output}");
}

#[test]
fn moon_wasm_opt_zero_builds_and_runs_without_optimizer() {
    let dir = Fixture::readonly("wasm_module_name/versioned");
    let target_dir = dir.target_dir().unwrap();
    let missing_opt = target_dir.join("missing-moon-wasm-opt");

    // Opting out must not invoke `moon-wasm-opt`, even for `--output-wat` and test execution.
    moon_cmd(&dir)
        .env("MOON_WASM_OPT", "0")
        .env("MOON_WASM_OPT_OVERRIDE", &missing_opt)
        .args(["build", "--release", "--target", "wasm", "--output-wat"])
        .assert()
        .success();
    let build_dir = target_dir.join("wasm/release/build/app");
    let unoptimized_bytes = std::fs::read(build_dir.join("app.wasm")).unwrap();
    assert!(build_dir.join("app.wat").is_file());
    assert!(!build_dir.join(".app.unoptimized.wasm").exists());

    moon_cmd(&dir)
        .env("MOON_WASM_OPT", "0")
        .env("MOON_WASM_OPT_OVERRIDE", &missing_opt)
        .args(["test", "--release", "--target", "wasm"])
        .assert()
        .success()
        .stdout_eq("Total tests: 2, passed: 2, failed: 0.\n");

    // Re-enabling optimization in the same target directory rebuilds `app.wasm` through `moon-wasm-opt`,
    // and opting out again switches back to the linker output cleanly.
    moon_cmd(&dir)
        .env_remove("MOON_WASM_OPT")
        .env_remove("MOON_WASM_OPT_OVERRIDE")
        .args(["build", "--release", "--target", "wasm"])
        .assert()
        .success();
    assert!(build_dir.join(".app.unoptimized.wasm").is_file());
    let optimized_bytes = std::fs::read(build_dir.join("app.wasm")).unwrap();
    assert_ne!(optimized_bytes, unoptimized_bytes);

    moon_cmd(&dir)
        .env("MOON_WASM_OPT", "0")
        .env("MOON_WASM_OPT_OVERRIDE", &missing_opt)
        .args(["build", "--release", "--target", "wasm"])
        .assert()
        .success();
    assert_eq!(
        std::fs::read(build_dir.join("app.wasm")).unwrap(),
        unoptimized_bytes
    );
}
