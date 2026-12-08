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
fn test_backtrace() {
    let dir = TestDir::new("backtrace.in");

    let out = get_err_stderr(&dir, ["run", "main"]);
    assert!(out.contains("main.foo"));
    assert!(out.contains("main.bar"));
    assert!(!out.contains("4main3foo"));
    assert!(!out.contains("4main3bar"));

    let out = get_err_stderr(&dir, ["run", "main", "--debug"]);
    assert!(out.contains("main.foo"));
    assert!(out.contains("main.bar"));
    assert!(!out.contains("4main3foo"));
    assert!(!out.contains("4main3bar"));
}

#[test]
fn bench2_test() {
    let dir = TestDir::new("bench2_test.in");
    moon_cmd(&dir)
        .args(["run", "main"])
        .assert()
        .success()
        .stdout_eq("ok[..]");
}

#[test]
fn cakenew_test() {
    let dir = TestDir::new("cakenew_test.in");
    moon_cmd(&dir)
        .args(["run", "main"])
        .assert()
        .success()
        .stdout_eq("Hello,[..]");
}

#[test]
fn capture_abort_test() {
    let dir = super::TestDir::new("capture_abort_test.in");
    moon_cmd(&dir).args(["run", "main"]).assert().failure();
}

#[test]
fn test_moon_run_with_cli_args() {
    let dir = TestDir::new("moon_run_with_cli_args.in");

    check(
        get_stdout(&dir, ["run", "--target", "wasm-gc", "main", "--dry-run"]),
        expect![[r#"
            moonc build-package ./main/exit_wasm_gc.mbt ./main/main_wasm.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg username/hello/main -pkg-type executable -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.mi:buffer' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.mi:debug' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/main:./main -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/build/main/main.core -main username/hello/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources username/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm-gc -g -O0 -source-map
            '$MOONRUN_OVERRIDE' ./_build/wasm-gc/debug/build/main/main.wasm --
        "#]],
    );

    build_graph::assert(
        moon_cmd(&dir).args([
            "run",
            "--target",
            "wasm-gc",
            "main",
            "--dry-run",
            "--",
            "中文",
            "😄👍",
            "hello",
            "1242",
        ]),
        expect_file!["./moon_run_with_cli_args_graph.jsonl"],
    );

    let s = get_stdout(
        &dir,
        [
            "run", "--target", "wasm-gc", "main", "--", "中文", "😄👍", "hello", "1242", "--flag",
        ],
    );
    let expected_args = "中文\n😄👍\nhello\n1242\n--flag\n";
    assert!(s.contains(expected_args));

    moon_cmd(&dir)
        .args(["build", "--target", "wasm-gc"])
        .assert()
        .success();
    let wasm_file = dir.join("_build/wasm-gc/debug/build/main/main.wasm");
    let stdout = moon_cmd(&dir)
        .arg("run")
        .arg(&wasm_file)
        .args(["--", "中文", "😄👍", "hello", "1242", "--flag"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let s = replace_dir(std::str::from_utf8(&stdout).unwrap(), &dir);
    assert!(s.contains(expected_args));

    let stdout = moon_cmd(&dir)
        .arg("run")
        .arg(&wasm_file)
        .args(["--dry-run", "--", "hello"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    check(
        replace_dir(std::str::from_utf8(&stdout).unwrap(), &dir),
        expect![[r#"
            '$MOONRUN_OVERRIDE' ./_build/wasm-gc/debug/build/main/main.wasm -- hello
        "#]],
    );

    let wasm_named_package = dir.join("main.wasm");
    std::fs::create_dir_all(&wasm_named_package).unwrap();
    std::fs::write(
        wasm_named_package.join("moon.pkg"),
        r#"
pkgtype(kind: "executable")
"#,
    )
    .unwrap();
    std::fs::write(
        wasm_named_package.join("main.mbt"),
        r#"fn main {
  println("package directory ending in wasm")
}
"#,
    )
    .unwrap();
    check(
        get_stdout(&dir, ["run", "main.wasm"]),
        expect![[r#"
            package directory ending in wasm
        "#]],
    );

    let s = get_stdout(
        &dir,
        [
            "run",
            "main",
            "--target",
            "js",
            "--warn-list",
            "@deprecated",
            "--",
            "中文",
            "😄👍",
            "hello",
            "1242",
            "--flag",
        ],
    );
    assert!(s.contains(expected_args));
}

#[test]
fn test_js() {
    let dir = TestDir::new("test_filter/test_filter");

    let output = get_stdout(
        &dir,
        [
            "test",
            "-p",
            "username/hello/lib",
            "--target",
            "js",
            "--sort-input",
            "--no-parallelize",
        ],
    );
    check(
        &output,
        expect![[r#"
            test A
            test hello_0
            test hello_1
            Total tests: 3, passed: 3, failed: 0.
        "#]],
    );

    let output = get_stdout(
        &dir,
        [
            "test",
            "-p",
            "username/hello/lib",
            "--file",
            "hello_wbtest.mbt",
            "-i",
            "1",
            "--target",
            "js",
            "--sort-input",
            "--no-parallelize",
        ],
    );
    check(
        &output,
        expect![[r#"
            test hello_1
            Total tests: 1, passed: 1, failed: 0.
        "#]],
    );
}

#[test]
fn test_large_test_selection() {
    let dir = TestDir::new_empty();
    std::fs::write(
        dir.join("moon.mod"),
        "name = \"repro/manyfiles\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("moon.pkg"), "").unwrap();
    std::fs::write(dir.join("lib.mbt"), "pub fn one() -> Int { 1 }\n").unwrap();
    for i in 1..=200 {
        std::fs::write(
            dir.join(format!(
                "a_fairly_long_descriptive_test_file_name_number_{i:03}_test.mbt"
            )),
            format!("test \"case {i:03}\" {{ assert_eq(@manyfiles.one(), 1) }}\n"),
        )
        .unwrap();
    }

    for backend in [
        "js",
        "wasm",
        "wasm-gc",
        "native",
        #[cfg(not(windows))]
        "llvm",
    ] {
        moon_cmd(&dir)
            .args(["test", "--target", backend])
            .assert()
            .success()
            .stdout_eq("Total tests: 200, passed: 200, failed: 0.\n");
    }
}

#[test]
fn test_stdout_can_contain_test_protocol_delimiters() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/streams\"").unwrap();
    std::fs::write(dir.join("moon.pkg"), "").unwrap();
    std::fs::write(
        dir.join("streams_test.mbt"),
        r#"test {
  println("----- BEGIN MOON TEST RESULT -----")
  println("user output")
  println("----- END MOON TEST RESULT -----")
  eprintln("user diagnostic")
}
"#,
    )
    .unwrap();
    for target in [
        "js",
        "native",
        #[cfg(not(windows))]
        "llvm",
    ] {
        let output = moon_cmd(&dir)
            .args(["test", "--target", target])
            .assert()
            .success()
            .stdout_eq(concat!(
                "----- BEGIN MOON TEST RESULT -----\n",
                "user output\n",
                "----- END MOON TEST RESULT -----\n",
                "Total tests: 1, passed: 1, failed: 0.\n",
            ));
        let stderr = std::str::from_utf8(&output.get_output().stderr).unwrap();
        assert!(
            stderr.lines().any(|line| line == "user diagnostic"),
            "{stderr}"
        );
        assert!(!stderr.contains("MOON TEST RESULT"), "{stderr}");
    }
}

#[test]
fn test_selection_argument_formats() {
    let root = TestDir::new_empty();
    let dir = root.join("project space ' 测试😀");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("moon.mod"), "name = \"test/selection\"\n").unwrap();
    std::fs::write(dir.join("moon.pkg"), "").unwrap();
    let files = [
        "-Case,测试 e\u{301}😀%2F_test.mbt",
        "{other}_test.mbt",
        #[cfg(unix)]
        "colon:name_test.mbt",
        #[cfg(unix)]
        "quote\"'\\back_test.mbt",
        #[cfg(unix)]
        "line\nbreak\ttab_test.mbt",
    ];
    for file in files {
        std::fs::write(
            dir.join(file),
            "test \"selected first\" { assert_eq(1, 1) }\n\
             test \"excluded\" { fail(\"must not execute\") }\n\
             test \"selected last\" { assert_eq(2, 2) }\n",
        )
        .unwrap();
    }
    // Nonmonotonic and repeated indices must survive argument decoding unchanged.
    let compact = files
        .iter()
        .map(|file| format!("{file}:2-3,0-1,2-3"))
        .collect::<Vec<_>>()
        .join("/");
    let single_ranges = files
        .iter()
        .map(|file| format!("{file}:2-3/{file}:0-1/{file}:2-3"))
        .collect::<Vec<_>>()
        .join("/");
    let expected: Vec<_> = files
        .iter()
        .flat_map(|file| {
            [2, 0, 2].map(|index| {
                serde_json::json!({
                    "type": "result", "file": file, "index": index,
                    "outcome": "return", "message": ""
                })
            })
        })
        .collect();
    let mut sorted_files = files;
    sorted_files.sort();
    let build_only_expected: Vec<_> = sorted_files
        .iter()
        .flat_map(|file| {
            [0, 2].map(|index| {
                serde_json::json!({
                    "type": "result", "file": file, "index": index,
                    "outcome": "return", "message": ""
                })
            })
        })
        .collect();

    for backend in [
        "js",
        "wasm",
        "wasm-gc",
        "native",
        #[cfg(not(windows))]
        "llvm",
    ] {
        // Exercise Moon's encoder too, including an argument starting with `-`.
        moon_cmd(&dir)
            .args([
                "test",
                "--target",
                backend,
                "--filter",
                "selected*",
                "--sort-input",
            ])
            .assert()
            .success()
            .stdout_eq(format!(
                "Total tests: {0}, passed: {0}, failed: 0.\n",
                files.len() * 2
            ));
        let build = moon_cmd(&dir)
            .args([
                "test",
                "--target",
                backend,
                "--build-only",
                "--filter",
                "selected*",
                "--sort-input",
            ])
            .assert()
            .success();
        let artifacts: serde_json::Value =
            serde_json::from_slice(&build.get_output().stdout).unwrap();
        let paths = artifacts["artifacts_path"].as_array().unwrap();
        assert_eq!(paths.len(), 1);
        // Match the runner's Windows path handling before launching the artifact.
        let executable = dunce::simplified(std::path::Path::new(paths[0].as_str().unwrap()));
        let mut selections = vec![
            (compact.as_str(), expected.as_slice(), false),
            (single_ranges.as_str(), expected.as_slice(), false),
            ("", &[], false),
        ];
        if backend == "js" {
            selections.push((
                artifacts["test_filter_args"][0].as_str().unwrap(),
                build_only_expected.as_slice(),
                true,
            ));
        }
        for (args, expected, from_build_only) in selections {
            let command = match backend {
                "js" => snapbox::cmd::Command::new(moonutil::toolchain::BINARIES.node_or_default())
                    .arg(executable)
                    .arg(args),
                "wasm" | "wasm-gc" => snapbox::cmd::Command::new(moonrun_bin())
                    .arg(format!("--test-args={args}"))
                    .arg(executable),
                _ => snapbox::cmd::Command::new(executable).arg(args),
            };
            let output = command.assert().success();
            let output = output.get_output();
            let (protocol, user_output) = match backend {
                "native" | "llvm" | "js" => (&output.stderr, &output.stdout),
                _ => (&output.stdout, &output.stderr),
            };
            assert!(user_output.is_empty(), "backend={backend}, args={args}");
            let mut events: Vec<serde_json::Value> = std::str::from_utf8(protocol)
                .unwrap()
                .lines()
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .filter(|event| event["type"] == "result")
                .collect();
            if from_build_only {
                // Compiler metadata controls file order; check the emitted selection.
                events.sort_by(|a, b| a["file"].as_str().cmp(&b["file"].as_str()));
            }
            assert_eq!(
                events.as_slice(),
                expected,
                "backend={backend}, args={args}"
            );
        }
    }
}
