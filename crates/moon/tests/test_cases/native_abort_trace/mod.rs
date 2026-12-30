use super::*;

#[test]
#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_arch = "x86_64")
))]
fn test_generated_c_native_run_preserves_abort_trace() {
    let dir = TestDir::new("native_abort_trace/native_abort_trace.in");
    // Empty `cc-flags` selects generated C while preserving default debug flags.
    std::fs::write(
        dir.join("cmd/main/moon.pkg"),
        "pkgtype(kind: \"executable\")\noptions(link: { \"native\": { \"cc-flags\": \"\" } })\n",
    )
    .unwrap();
    snapbox::cmd::Command::new(moon_bin())
        .with_assert(snapbox::Assert::new().redact_with(
            moon_test_util::stack_trace::stack_trace_redactions(dir.as_ref()),
        ))
        .current_dir(&dir)
        .args(["run", "--target", "native", "cmd/main"])
        .assert()
        .code(128 + libc::SIGABRT)
        .stdout_eq("Hello\n")
        // Ubuntu's native runtime can unwind past main into libc startup,
        // producing `???` frames without libc debug info. This also happens
        // with generated C and --debug. Allow that existing tail while keeping
        // MoonBit frames and source lines exact to catch missing -g.
        .stderr_eq(snapbox::str![[r#"
PanicError
    at @moonbitlang/core/[..].Option::unwrap[Int] ([CORE_PATH]/builtin/option.mbt:[..])
    at @username/scratch/cmd/main.g ([..]cmd/main/main.mbt:14)
    at @username/scratch/cmd/main.f ([..]cmd/main/main.mbt:9)
    at main ([..]cmd/main/main.mbt:4)
...

"#]]);
}

#[test]
fn test_native_abort_trace() {
    let dir = TestDir::new("native_abort_trace/native_abort_trace.in");
    let redactions = moon_test_util::stack_trace::stack_trace_redactions(dir.as_ref());
    // The new native runtime aborts after reporting the panic, while the legacy
    // runtime reports a runtime error and exits 255.
    let exits_via_signal = cfg!(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(
            target_os = "linux",
            any(target_arch = "aarch64", target_arch = "x86_64")
        )
    ));
    let expected_stderr = if exits_via_signal {
        snapbox::str![[r#"
PanicError
    at [..]Option::unwrap[..]Int[..] ([CORE_PATH]/builtin/option.mbt:[..])
    at [..]username/scratch/cmd/main.g ([..]/cmd/main/main.mbt:[..])
    at [..]username/scratch/cmd/main.f ([..]/cmd/main/main.mbt:[..])
    at moonbit_main ([..]/cmd/main/main.mbt:[..])
    at main ([..]/cmd/main/main.mbt:[..])
...

"#]]
    } else {
        snapbox::str![[r#"
RUNTIME ERROR: abort() called
[CORE_PATH]/builtin/option.mbt[LINE_NUMBER] at @moonbitlang/core/[..].Option::unwrap[Int]
[..]/cmd/main/main.mbt[LINE_NUMBER] by @username/scratch/cmd/main.g
[..]/cmd/main/main.mbt[LINE_NUMBER] by @username/scratch/cmd/main.f
[..]/cmd/main/main.mbt[LINE_NUMBER] by main

"#]]
    };
    let assert = snapbox::cmd::Command::new(moon_bin())
        .with_assert(snapbox::Assert::new().redact_with(redactions))
        .current_dir(&dir)
        .args(["run", "--target", "native", "cmd/main"])
        .assert();
    let expected_code = if exits_via_signal {
        128 + libc::SIGABRT
    } else {
        255
    };
    assert
        .code(expected_code)
        .stdout_eq("Hello\n")
        .stderr_eq(expected_stderr);
}
