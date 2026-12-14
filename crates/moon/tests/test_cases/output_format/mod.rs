use super::*;

#[test]
fn output_wat_warns_once_per_invocation() {
    let dir = Fixture::readonly("output_format");
    // Both backends plan WAT output, but the user supplied the flag only once.
    moon_cmd(&dir)
        .args(["build", "--target", "wasm,wasm-gc", "--output-wat", "--dry-run"])
        .assert()
        .success()
        .stderr_eq("Warning: `--output-wat` is deprecated. Use `wasm-tools print` on the generated .wasm file instead.\n");
}

#[test]
fn test_output_format() {
    let dir = TestDir::new("output_format");

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["clean"])
        .assert()
        .success();

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["build", "-q"])
        .assert()
        .success();
    assert!(
        dir.join(format!(
            "_build/{}/debug/build/main/main.wasm",
            TargetBackend::default().to_backend_ext()
        ))
        .exists()
    );
    assert!(
        !dir.join(format!(
            "_build/{}/debug/build/main/main.wat",
            TargetBackend::default().to_backend_ext()
        ))
        .exists()
    );

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["clean"])
        .assert()
        .success();

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["build", "-q", "--output-wat"])
        .assert()
        .success()
        .stderr_eq("");
    assert!(
        dir.join(format!(
            "_build/{}/debug/build/main/main.wat",
            TargetBackend::default().to_backend_ext()
        ))
        .exists()
    );
    assert_eq!(
        dir.join(format!(
            "_build/{}/debug/build/main/main.wasm",
            TargetBackend::default().to_backend_ext()
        ))
        .exists(),
        TargetBackend::default() == TargetBackend::Wasm
    );

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["clean"])
        .assert()
        .success();

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["run", "main"])
        .assert()
        .success();
    assert!(
        !dir.join(format!(
            "_build/{}/debug/build/main/main.wat",
            TargetBackend::default().to_backend_ext()
        ))
        .exists()
    );
    assert!(
        dir.join(format!(
            "_build/{}/debug/build/main/main.wasm",
            TargetBackend::default().to_backend_ext()
        ))
        .exists()
    );

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["clean"])
        .assert()
        .success();

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["run", "main", "--target", "wasm-gc", "--output-wat"])
        .assert()
        .failure();

    // Linear-memory Wasm runs the binary and also writes its disassembly.
    moon_cmd(&dir)
        .args(["run", "main", "--target", "wasm", "--output-wat"])
        .assert()
        .success();
    let wasm = dir.join("_build/wasm/debug/build/main/main.wasm");
    assert_eq!(
        std::fs::read_to_string(wasm.with_extension("wat")).unwrap(),
        wasmprinter::print_file(wasm).unwrap(),
    );

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["clean"])
        .assert()
        .success();
}
