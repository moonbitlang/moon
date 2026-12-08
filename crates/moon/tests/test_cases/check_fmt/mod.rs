use super::*;

#[test]
fn test_check_fmt() {
    let dir = TestDir::new("check_fmt.in");

    let output = get_stdout(&dir, ["check", "--fmt"]);

    assert!(output.contains("File not formatted: $ROOT/check_fmt.mbt"));
    assert!(output.contains("File not formatted: $ROOT/cmd/main/main.mbt"));

    // Run `moon check --fmt` a second time to verify that the `can_dirty_on_output`
    // behavior works correctly (formatting checks are re-run each time).
    // This tests the idempotent behavior of the warn-only mode.
    let output = get_stdout(&dir, ["check", "--fmt"]);
    assert!(output.contains("File not formatted: $ROOT/check_fmt.mbt"));
    assert!(output.contains("File not formatted: $ROOT/cmd/main/main.mbt"));
}

#[test]
fn test_check_fmt_skips_filtered_paths() {
    let dir = TestDir::new("check_fmt.in");
    std::fs::create_dir_all(dir.join("notes")).unwrap();
    std::fs::write(dir.join("notes/README.txt"), "not a package").unwrap();

    let output = get_stdout(&dir, ["check", "cmd/main", "notes", "--fmt"]);
    assert!(
        output.contains("File not formatted: $ROOT/cmd/main/main.mbt"),
        "stdout: {output}"
    );
    assert!(
        !output.contains("File not formatted: $ROOT/check_fmt.mbt"),
        "stdout: {output}"
    );

    let stderr = get_stderr(&dir, ["check", "cmd/main", "notes", "--fmt", "--verbose"]);
    assert_eq!(
        stderr.matches("skipping path `notes`").count(),
        1,
        "check reports skipped paths once: {stderr}"
    );
    assert_eq!(
        stderr.matches("Finished.").count(),
        1,
        "only check prints a completion summary: {stderr}"
    );
}

#[test]
fn check_reports_manifest_warnings_after_formatting() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/fmt\"\n").unwrap();
    std::fs::write(
        dir.join("moon.pkg"),
        "warnings = \"@27\"\n\noptions(\n  link: false,\n)\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lib.mbt"),
        "///|\npub fn f() -> Bool {\n  true\n}\n",
    )
    .unwrap();
    moon_cmd(&dir)
        .args(["check", "--fmt", "--warn-list=-27", "--quiet"])
        .assert()
        .success()
        .stderr_eq("");
    let result = moon_cmd(&dir)
        .args(["check", "--fmt", "--output-json", "--quiet"])
        .assert()
        .code(1)
        .stderr_eq("");
    // The single diagnostic is rendered by check using its output mode.
    let diagnostic: serde_json::Value =
        serde_json::from_slice(&result.get_output().stdout).unwrap();
    assert_eq!(diagnostic["error_code"], 27);
    assert_eq!(diagnostic["level"], "error");
    assert_eq!(diagnostic["loc"], "4:3-4:7");
}
