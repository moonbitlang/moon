use super::*;

#[test]
fn panic_benchmarks_are_unsupported() {
    let dir = Fixture::readonly("bench2.in");
    for target in [
        "wasm",
        "wasm-gc",
        "js",
        "native",
        #[cfg(not(windows))]
        "llvm",
    ] {
        let args = ["bench", "bench2_test.mbt", "--target", target];
        moon_cmd(&dir)
            .args(args)
            .assert()
            .success()
            .stdout_eq(snapbox::str![[r#"
[username/bench2] bench bench2_test.mbt:23 (#2) ok
time (mean ± σ)         range (min … max)[..]
 [..] runs
Total tests: 3, passed: 1, failed: 0, unsupported: 2.

"#]]);
        // Both the prefixed and annotated benchmarks are omitted even by index.
        moon_cmd(&dir)
            .args(args)
            .args(["--index", "3-5", "--build-only"])
            .assert()
            .success()
            .stdout_eq("{\"artifacts_path\":[]}\n");
    }
}

#[test]
fn test_bench() {
    let dir = TestDir::new("bench2.in");
    let out = get_stdout(&dir, ["bench"]);
    assert!(out.contains("[username/bench2] bench bench2_test.mbt:23 (#2) ok"));
    assert!(out.contains("[username/bench2] bench bench2.mbt:23 (#0) ok"));

    let out = get_stdout(
        &dir,
        ["bench", "-p", "bench2", "--file", "bench2.mbt", "-i", "0"],
    );
    assert!(!(out.contains("[username/bench2] bench bench2_test.mbt:23 (#2) ok")));
    assert!(out.contains("[username/bench2] bench bench2.mbt:23 (#0) ok"));
}
