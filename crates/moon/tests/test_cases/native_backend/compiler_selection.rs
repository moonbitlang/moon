use crate::{TestDir, moon_cmd};

#[test]
fn missing_compiler_override_is_not_replaced_by_msvc() {
    let dir = TestDir::new("native_backend/compiler_selection");
    moon_cmd(&dir)
        .env("MOON_CC", "moon-missing-gcc")
        .env("MOONBIT_NEW_NATIVE", "1")
        .args(["build", "--target", "native", "--debug", "--dry-run"])
        .assert()
        .failure()
        .stderr_eq(snapbox::str![[r#"
...
[..]native compiler executable `moon-missing-gcc`[..]
...
"#]]);
}

// The stub reports whether Clang used the static MSVC CRT. The intermediate
// distinguishes direct object output from a successful generated-C fallback.
fn assert_msvc_clang_run(dir: &TestDir, env_cc: Option<&str>) {
    if which::which("clang").is_err() {
        assert!(std::env::var_os("CI").is_none(), "clang missing in CI");
        eprintln!("skipping compiler selection test: clang is unavailable");
        return;
    }
    let sdk = moonutil::compiler_flags::resolve_windows_msvc_toolchain().unwrap();
    let sdk_env = sdk.msvc_environment().unwrap().command_env();
    let probe = std::process::Command::new("clang")
        .envs(sdk_env.iter().cloned())
        .arg("-dumpmachine")
        .output()
        .expect("probe Clang in the selected SDK environment");
    assert!(probe.status.success(), "{probe:?}");
    let target = std::str::from_utf8(&probe.stdout).unwrap().trim();
    let (arch, _) = target.split_once('-').expect("Clang target triple");
    let command = moon_cmd(dir)
        .envs(sdk_env.iter().cloned())
        .env_remove("MOON_CC")
        .env_remove("MOON_AR")
        .env_remove("MOON_CC_WRAPPER")
        .envs(env_cc.map(|cc| ("MOON_CC", cc)))
        .env("MOONBIT_NEW_NATIVE", "1")
        .args(["run", "main", "--target", "native", "--debug"]);
    // The SDK libraries match the Moon binary. A Clang with a different target
    // can verify the fallback plan without linking or running a mixed-ABI binary.
    if arch != std::env::consts::ARCH || !target.contains("-windows-msvc") {
        command
            .arg("--dry-run")
            .assert()
            .success()
            .stdout_eq(snapbox::str![[r#"
...
[..]moonc[..] link-core[..] -o [..]main.c.zst[..]
...
"#]]);
        return;
    }
    command.assert().success().stdout_eq("1\n");
    let main_dir = dir.join("_build/native/debug/build/main");
    assert!(main_dir.join("__moonbit_link_core__/main.obj").is_file());
    assert_eq!(main_dir.join("main.c.zst").is_file(), arch != "x86_64");
}

#[test]
fn env_clang_builds_and_runs_native() {
    let dir = TestDir::new("native_backend/compiler_selection");
    assert_msvc_clang_run(&dir, Some("clang"));
}

#[test]
fn package_clang_builds_and_runs_native() {
    let dir = TestDir::new("native_backend/compiler_selection");
    std::fs::write(
        dir.join("main/moon.pkg"),
        r#"
options(
  "is-main": true,
  "native-stub": ["stub.c"],
  link: { "native": { "cc": "clang", "stub-cc": "clang" } },
)
"#,
    )
    .unwrap();
    assert_msvc_clang_run(&dir, None);
}

#[test]
fn stub_clang_builds_and_runs_native() {
    let dir = TestDir::new("native_backend/compiler_selection");
    // The program uses the default compiler; only its stub requests Clang.
    std::fs::write(
        dir.join("main/moon.pkg"),
        r#"
options(
  "is-main": true,
  "native-stub": ["stub.c"],
  link: { "native": { "stub-cc": "clang" } },
)
"#,
    )
    .unwrap();
    assert_msvc_clang_run(&dir, None);
}

#[test]
fn bare_clang_cl_overrides_run_the_requested_compiler() {
    if which::which("clang-cl").is_err() {
        assert!(std::env::var_os("CI").is_none(), "clang-cl missing in CI");
        eprintln!("skipping compiler selection test: clang-cl is unavailable");
        return;
    }

    // The C stub prints 1 only when compiled by Clang with the static MSVC CRT.
    let run = |dir: &TestDir| {
        moon_cmd(dir)
            .env_remove("MOON_CC")
            .env_remove("MOON_AR")
            .env_remove("MOON_CC_WRAPPER")
            .env("MOONBIT_NEW_NATIVE", "1")
            .args(["run", "main", "--target", "native"])
    };

    // Exercise the environment override on the direct-object debug path.
    let dir = TestDir::new("native_backend/compiler_selection");
    run(&dir)
        .env("MOON_CC", "clang-cl")
        .arg("--debug")
        .assert()
        .success()
        .stdout_eq("1\n");

    // Exercise the package override on the generated-C release path.
    let dir = TestDir::new("native_backend/compiler_selection");
    std::fs::write(
        dir.join("main/moon.pkg"),
        r#"options(
  "is-main": true,
  "native-stub": ["stub.c"],
  link: { "native": { "cc": "clang-cl.exe", "stub-cc": "clang-cl.exe" } },
)
"#,
    )
    .unwrap();
    run(&dir)
        .arg("--release")
        .assert()
        .success()
        .stdout_eq("1\n");
}
