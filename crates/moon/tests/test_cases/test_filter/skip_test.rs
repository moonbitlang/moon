use crate::{Fixture, get_stdout, moon_cmd};

#[test]
fn test_skip_noncontiguous() {
    let dir = Fixture::readonly("test_filter/skip_test");
    let stdout = get_stdout(&dir, ["test", "--verbose"]);
    assert!(
        !stdout.contains("hello_0"),
        "Expected hello_0 to be skipped, got:\n{stdout}"
    );
    assert!(
        stdout.contains("hello_1"),
        "Expected hello_1 to run, got:\n{stdout}"
    );
    assert!(
        !stdout.contains("hello_2"),
        "Expected hello_2 to be skipped, got:\n{stdout}"
    );
    assert!(
        stdout.contains("hello_3"),
        "Expected hello_3 to run, got:\n{stdout}"
    );
    assert_eq!(
        stdout.lines().last(),
        Some("Total tests: 4, passed: 2, failed: 0, skipped: 2.")
    );
}

#[test]
fn counts_only_matching_skipped_tests_without_launching_the_driver() {
    let dir = Fixture::readonly("test_filter/skip_test");
    moon_cmd(&dir)
        .args([
            "test",
            "--filter",
            "hello_0",
            "--verbose",
            "--test-failure-json",
        ])
        .assert()
        .success()
        .stdout_eq("Total tests: 1, passed: 0, failed: 0, skipped: 1.\n")
        .stderr_eq("");
}

#[test]
fn snapshot_rerun_keeps_skips_from_the_original_file_selection() {
    let dir = Fixture::copied("test_filter/skip_test");
    std::fs::write(
        dir.join("lib/update.mbt"),
        r#"#skip("run explicitly")
test "skipped" { fail("must not run") }

test "updated" { inspect(1, content="0") }
"#,
    )
    .unwrap();
    moon_cmd(&dir)
        .args(["test", "lib/update.mbt", "--update"])
        .assert()
        .success()
        .stdout_eq("Total tests: 2, passed: 1, failed: 0, skipped: 1.\n");
}
