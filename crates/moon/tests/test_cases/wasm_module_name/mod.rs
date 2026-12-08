use super::*;

const MODULE_NAME_FLAG: &str = "-wasm-module-name";
const VERSIONED_PACKAGE_NAME: &str = "example/wasm-module-name/app@0.0.0";
const UNVERSIONED_PACKAGE_NAME: &str = "example/wasm-module-name/app";

fn linked_wasm_module_names(output: &str) -> Vec<&str> {
    output
        .lines()
        .filter(|line| line.contains("moonc link-core"))
        .filter_map(|line| {
            line.split_once(MODULE_NAME_FLAG)
                .and_then(|(_, value)| value.split_whitespace().next())
        })
        .collect()
}

#[test]
fn release_binary_wasm_builds_name_the_linked_package() {
    let dir = TestDir::new("wasm_module_name/versioned");

    for target in ["wasm", "wasm-gc"] {
        let output = get_stdout(
            &dir,
            [
                "build",
                "--release",
                "--target",
                target,
                "--dry-run",
                "--sort-input",
            ],
        );
        assert_eq!(
            linked_wasm_module_names(&output),
            [VERSIONED_PACKAGE_NAME],
            "unexpected module names for {target}:\n{output}"
        );
        assert_eq!(output.contains("moon-wasm-opt"), target == "wasm");
    }
}

#[test]
fn release_binary_wasm_build_omits_an_undeclared_version() {
    let dir = TestDir::new("wasm_module_name/unversioned");
    let output = get_stdout(
        &dir,
        [
            "build",
            "--release",
            "--target",
            "wasm",
            "--dry-run",
            "--sort-input",
        ],
    );

    assert_eq!(
        linked_wasm_module_names(&output),
        [UNVERSIONED_PACKAGE_NAME]
    );
}

#[test]
fn wat_disassembles_the_same_binary_with_the_requested_names() {
    let dir = Fixture::readonly("wasm_module_name/versioned");
    for (profile, strip, separate) in [
        ("release", "--strip", "0"),
        ("release", "--no-strip", "0"),
        ("release", "--no-strip", "1"),
        ("debug", "--no-strip", "1"),
    ] {
        let profile_flag = format!("--{profile}");
        let args = ["build", &profile_flag, "--target", "wasm", strip];
        let env = [("MOON_SEPARATE_COMPILATION", separate)];
        get_stdout_with_envs(&dir, args, env);
        let wasm = dir
            .target_dir()
            .unwrap()
            .join("wasm")
            .join(profile)
            .join("build/app/app.wasm");
        let binary = std::fs::read(&wasm).unwrap();
        let output = get_stdout_with_envs(&dir, args.into_iter().chain(["--output-wat"]), env);
        assert_eq!(output.lines().filter(|l| l.ends_with(".wat")).count(), 1);
        assert!(!output.lines().any(|l| l.ends_with(".wasm")));
        let wat = std::fs::read_to_string(wasm.with_extension("wat")).unwrap();

        assert_eq!(std::fs::read(&wasm).unwrap(), binary);
        assert_eq!(wat, wasmprinter::print_bytes(&binary).unwrap());
        if separate == "0" {
            assert!(wat.starts_with(&format!("(module ${VERSIONED_PACKAGE_NAME}\n")));
        }
        assert_eq!(
            wat.lines().any(|line| line.starts_with("  (func $")),
            strip == "--no-strip"
        );
    }
}

#[test]
fn debug_and_other_backends_do_not_optimize_wasm() {
    let dir = TestDir::new("wasm_module_name/versioned");
    let cases: &[(&[&str], &str)] = &[
        (&["build", "--target", "wasm", "--dry-run"], "debug Wasm"),
        (
            &["build", "--target", "wasm-gc", "--dry-run"],
            "debug WasmGC",
        ),
        (
            &[
                "build",
                "--release",
                "--target",
                "wasm-gc",
                "--output-wat",
                "--dry-run",
            ],
            "WasmGC WAT",
        ),
        (
            &["build", "--release", "--target", "js", "--dry-run"],
            "JavaScript",
        ),
        (
            &["build", "--release", "--target", "native", "--dry-run"],
            "Native",
        ),
        (
            &["build", "--release", "--target", "llvm", "--dry-run"],
            "LLVM",
        ),
    ];

    for (args, description) in cases {
        let output = get_stdout(&dir, args.iter().copied());
        assert!(!output.contains("moon-wasm-opt"), "{description}: {output}");
        assert!(
            !output.contains(MODULE_NAME_FLAG),
            "{description} unexpectedly set a Wasm module name:\n{output}"
        );
    }
}

#[test]
fn release_wasm_tests_use_the_source_package_name() {
    let dir = TestDir::new("wasm_module_name/versioned");
    let output = get_stdout(
        &dir,
        [
            "test",
            "--release",
            "--target",
            "wasm-gc",
            "--dry-run",
            "--sort-input",
        ],
    );
    let mut module_names = linked_wasm_module_names(&output);
    module_names.sort_unstable();

    assert_eq!(
        module_names,
        [VERSIONED_PACKAGE_NAME, VERSIONED_PACKAGE_NAME]
    );
}
