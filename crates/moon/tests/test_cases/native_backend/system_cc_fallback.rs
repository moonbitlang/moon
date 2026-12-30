use crate::{TestDir, moon_process_cmd};
use expect_test::expect_file;

use super::unix_graph::{assert_native_backend_graph, prepend_to_path};

#[test]
fn test_native_backend_system_cc_fallback() {
    let dir = TestDir::new("native_backend/system_cc_fallback");
    // Empty `cc-flags` selects generated C while keeping default system-cc flags.
    let main_pkg = dir.join("main/moon.pkg");
    let original = std::fs::read_to_string(&main_pkg).unwrap();
    std::fs::write(
        &main_pkg,
        format!("{original}\noptions(link: {{ \"native\": {{ \"cc-flags\": \"\" }} }})\n"),
    )
    .unwrap();
    let fake_bin = dir.join("fake-toolchain/bin");
    let fake_path = prepend_to_path(&fake_bin);
    let envs = &[("PATH", fake_path.as_str())];
    assert_native_backend_graph(
        &dir,
        &["build", "--target", "native", "--dry-run", "--sort-input"],
        envs,
        if cfg!(target_os = "macos") {
            expect_file!["system_cc_fallback/build_native_macos_graph.jsonl.snap"]
        } else {
            expect_file!["system_cc_fallback/build_native_graph.jsonl.snap"]
        },
    );

    assert_native_backend_graph(
        &dir,
        &["test", "--target", "native", "--dry-run", "--sort-input"],
        envs,
        if cfg!(target_os = "macos") {
            expect_file!["system_cc_fallback/test_native_macos_graph.jsonl.snap"]
        } else {
            expect_file!["system_cc_fallback/test_native_linux_graph.jsonl.snap"]
        },
    );
}

#[test]
fn test_native_system_cc_when_moon_spawned_from_other_dir() {
    let dir = TestDir::new("workspace_basic.in");
    let spawn_dir = dir.join("spawn");
    std::fs::create_dir(&spawn_dir).expect("failed to create spawn directory");

    let output = moon_process_cmd(&spawn_dir)
        .env_remove("MOON_CC")
        .args([
            "-C",
            "..",
            "test",
            "--target",
            "native",
            "--no-parallelize",
            "--sort-input",
        ])
        .output()
        .expect("failed to run native tests with the system C compiler");
    assert!(
        output.status.success(),
        "native system-CC test failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Total tests: 2, passed: 2, failed: 0."),
        "native system-CC test stdout did not contain expected summary\nstdout:\n{stdout}",
    );
}
