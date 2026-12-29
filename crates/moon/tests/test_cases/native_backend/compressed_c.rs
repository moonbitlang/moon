#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use crate::{TestDir, get_stdout_with_envs, moon_cmd};

#[test]
fn compressed_c_uses_zst_by_default_and_opts_out_with_zero() {
    let dir = TestDir::new("native_backend/new_native_e2e");

    let default_dry_run = get_stdout_with_envs(
        &dir,
        ["build", "--target", "native", "--dry-run"],
        [("MOONBIT_NEW_NATIVE", "0")],
    );
    assert!(
        default_dry_run
            .lines()
            .any(|line| line.contains("moonc link-core") && line.contains("main.c.zst")),
        "default generated-C build should link to .c.zst:\n{default_dry_run}"
    );
    assert!(
        default_dry_run.lines().any(|line| {
            line.contains("tool compile-zst-c")
                && line.contains("--input")
                && line.contains("main.c.zst")
        }),
        "default generated-C build should compile through moon tool compile-zst-c:\n{default_dry_run}"
    );
    #[cfg(unix)]
    assert!(
        default_dry_run.lines().any(|line| {
            line.contains("tool compile-zst-c")
                && !line.contains("--temp-file")
                && line.contains(" -x c -")
        }),
        "GCC-like compilers without a wrapper should stream generated C via stdin:\n{default_dry_run}"
    );

    let uncompressed_dry_run = get_stdout_with_envs(
        &dir,
        ["build", "--target", "native", "--dry-run"],
        [("MOONBIT_NEW_NATIVE", "0"), ("MOON_COMPRESSED_C", "0")],
    );
    assert!(
        !uncompressed_dry_run.contains("main.c.zst")
            && !uncompressed_dry_run.contains("compile-zst-c"),
        "MOON_COMPRESSED_C=0 should emit plain .c directly:\n{uncompressed_dry_run}"
    );
    assert!(
        uncompressed_dry_run
            .lines()
            .any(|line| line.contains("moonc link-core") && line.contains("main.c")),
        "MOON_COMPRESSED_C=0 should link to plain main.c:\n{uncompressed_dry_run}"
    );

    // Verify real execution works in both modes.
    moon_cmd(&dir)
        .env("MOONBIT_NEW_NATIVE", "0")
        .env_remove("MOON_COMPRESSED_C")
        .args(["run", "main", "--target", "native"])
        .assert()
        .success()
        .stdout_eq("new native run ok\n");
    assert!(
        dir.join("_build/native/debug/build/main/main.c.zst")
            .is_file()
    );

    moon_cmd(&dir)
        .env("MOONBIT_NEW_NATIVE", "0")
        .env("MOON_COMPRESSED_C", "0")
        .args(["run", "main", "--target", "native"])
        .assert()
        .success()
        .stdout_eq("new native run ok\n");
    assert!(dir.join("_build/native/debug/build/main/main.c").is_file());
}

#[cfg(unix)]
#[test]
fn compressed_c_falls_back_to_cleaned_temp_file_for_cc_wrapper() {
    let dir = TestDir::new("native_backend/compiler_wrapper");
    let wrapper = dir.join("wrapper");
    std::fs::write(&wrapper, "#!/bin/sh\nexec \"$@\"\n").unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();

    let dry_run = get_stdout_with_envs(
        &dir,
        ["build", "--target", "native", "--dry-run"],
        [
            ("MOONBIT_NEW_NATIVE", "0"),
            ("MOON_CC_WRAPPER", wrapper.to_string_lossy().as_ref()),
        ],
    );
    assert!(
        dry_run.lines().any(|line| {
            line.contains("tool compile-zst-c")
                && line.contains("--input")
                && line.contains("main.c.zst")
                && line.contains("--temp-file")
                && line.contains("__moonbit_link_core__/main.c")
                && !line.contains(" -x c -")
        }),
        "MOON_CC_WRAPPER should fall back to deterministic temp file:\n{dry_run}"
    );

    moon_cmd(&dir)
        .env("MOONBIT_NEW_NATIVE", "0")
        .env("MOON_CC_WRAPPER", &wrapper)
        .args(["build", "--target", "native"])
        .assert()
        .success();

    assert!(
        dir.join("_build/native/debug/build/main/main.c.zst")
            .is_file()
    );
    assert!(
        !dir.join("_build/native/debug/build/main/__moonbit_link_core__/main.c")
            .exists(),
        "temporary decompressed C file must be removed after compilation"
    );
}

#[cfg(unix)]
#[test]
fn compressed_c_stdin_works_with_clang_werror_cc_flags() {
    let dir = TestDir::new("native_backend/new_native_e2e");
    let cc = which::which("clang")
        .or_else(|_| which::which("cc"))
        .or_else(|_| which::which("gcc"))
        .expect("a host C compiler should exist on Unix");
    std::fs::write(
        dir.join("main/moon.pkg"),
        r#"options(
  "is-main": true,
  link: { "native": { "cc-flags": "-Werror" } },
)
"#,
    )
    .unwrap();

    let dry_run_out = moon_cmd(&dir)
        .env("MOONBIT_NEW_NATIVE", "0")
        .env("MOON_CC", &cc)
        .env_remove("MOON_COMPRESSED_C")
        .env_remove("MOON_CC_WRAPPER")
        .args(["build", "--target", "native", "--dry-run"])
        .output()
        .unwrap();
    assert!(dry_run_out.status.success());
    let dry_run = String::from_utf8_lossy(&dry_run_out.stdout);
    assert!(
        dry_run.lines().any(|line| {
            line.contains("tool compile-zst-c")
                && line.contains("-Werror -x c -")
                && !line.contains("-x none")
        }),
        "stdin compilation with cc-flags must place -x c - after user flags without -x none:\n{dry_run}"
    );

    moon_cmd(&dir)
        .env("MOONBIT_NEW_NATIVE", "0")
        .env("MOON_CC", &cc)
        .env_remove("MOON_COMPRESSED_C")
        .env_remove("MOON_CC_WRAPPER")
        .args(["run", "main", "--target", "native"])
        .assert()
        .success()
        .stdout_eq("new native run ok\n");

    // A literal `--` in user cc-flags must fall back to temp-file delivery so
    // `-x c -` is never appended after `--`.
    std::fs::write(
        dir.join("main/moon.pkg"),
        r#"options(
  "is-main": true,
  link: { "native": { "cc-flags": "--" } },
)
"#,
    )
    .unwrap();
    let double_dash_out = moon_cmd(&dir)
        .env("MOONBIT_NEW_NATIVE", "0")
        .env("MOON_CC", &cc)
        .env_remove("MOON_COMPRESSED_C")
        .env_remove("MOON_CC_WRAPPER")
        .args(["build", "--target", "native", "--dry-run"])
        .output()
        .unwrap();
    assert!(double_dash_out.status.success());
    let double_dash_dry_run = String::from_utf8_lossy(&double_dash_out.stdout);
    assert!(
        double_dash_dry_run.lines().any(|line| {
            line.contains("tool compile-zst-c")
                && line.contains("--temp-file")
                && line.contains("__moonbit_link_core__/main.c")
                && !line.contains(" -x c -")
        }),
        "cc-flags containing `--` should fall back to temp-file delivery:\n{double_dash_dry_run}"
    );
}
