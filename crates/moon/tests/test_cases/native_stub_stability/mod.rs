#[cfg(unix)]
use crate::get_stdout_with_envs;
use crate::{TestDir, get_stdout, moon_cmd};

#[test]
fn test_obsolete_stub_link_settings_do_not_affect_native_builds() {
    // Given real C stubs and obsolete settings that would fail if interpreted
    // as shell arguments or linker inputs.
    let dir = TestDir::new("native_stub_archive_membership");
    std::fs::write(
        dir.join("lib/moon.pkg"),
        r#"options(
  "native-stub": ["entry.c", "old.c"],
  link: {"native": {
    "stub-cc-link-flags": "'",
    "stub-lib-deps": ["does-not-exist.o"]
  }}
)"#,
    )
    .unwrap();

    // When compiled, archived and linked with the real native toolchain,
    // the executable still calls the C stub successfully.
    moon_cmd(&dir)
        .args(["run", "main", "--target", "native"])
        .assert()
        .success()
        .stdout_eq("1\n");
}

/// Ensure that the C stub linking order is stable and does not change between runs.
///
/// This have 3 native stubs, so there are 3! = 6 possible linking orders.
/// By running it 5 times, the chance of it being unstable but lucky enough is
/// (1/6)^4 ~= 0.08%, which is acceptable for a test.
#[test]
fn test_native_stub_linking_order_stability() {
    let dir = TestDir::new("native_stub_stability");

    let mut stdouts = vec![];
    for _ in 0..5 {
        let stdout = get_stdout(&dir, ["run", "main", "--target", "native", "--dry-run"]);
        stdouts.push(stdout);
    }

    let stdout1 = &stdouts[0];
    for stdout in &stdouts[1..] {
        assert_eq!(
            stdout1, stdout,
            "dry run result differs between runs: \n{}\n{}",
            stdout1, stdout
        );
    }
}

#[cfg(unix)]
#[test]
fn test_native_stub_archive_drops_removed_members_without_clean() {
    let dir = TestDir::new("native_stub_archive_membership");
    let cc = which::which("cc").expect("C compiler should be available");
    let ar = which::which("ar").expect("ar should be available");
    let envs = [("MOON_CC", cc.as_os_str()), ("MOON_AR", ar.as_os_str())];

    assert_eq!(
        get_stdout_with_envs(&dir, ["run", "main", "--target", "native"], envs),
        "1\n"
    );

    std::fs::write(
        dir.join("lib/moon.pkg"),
        r#"options(
  "native-stub": [
    "entry.c",
    "new.c"
  ]
)"#,
    )
    .unwrap();

    assert_eq!(
        get_stdout_with_envs(&dir, ["run", "main", "--target", "native"], envs),
        "2\n"
    );
}

#[test]
fn oversized_native_archive_and_final_link_run_with_response_files() {
    let dir = TestDir::new("native_stub_archive_membership");

    // The last C stub supplies the symbol needed by entry.c. Losing the tail
    // of the archiver's member list will therefore also fail the final link.
    let mut stubs = vec![String::from("entry.c")];
    for i in 0..240 {
        let name = format!("member_{i:03}_{}.c", "long_name_".repeat(10));
        std::fs::write(dir.join(format!("lib/{name}")), format!("int stub_{i};\n")).unwrap();
        stubs.push(name);
    }
    let last = "末尾 member.c";
    std::fs::rename(dir.join("lib/old.c"), dir.join(format!("lib/{last}"))).unwrap();
    stubs.push(last.into());
    std::fs::write(
        dir.join("lib/moon.pkg"),
        format!("options(\"native-stub\": {})\n", serde_json::json!(stubs)),
    )
    .unwrap();

    // Supply real search paths without depending on platform-specific linker flags.
    std::fs::write(
        dir.join("moon.mod"),
        r#"
name = "native_stub_archive_membership"
options("--moonbit-unstable-prebuild": "build.cjs")
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("build.cjs"),
        r#"
const fs = require("node:fs")
const path = require("node:path").resolve("search 目录 " + "a".repeat(80))
fs.mkdirSync(path, {recursive: true})
console.log(JSON.stringify({link_configs: [{
  package: "native_stub_archive_membership/main",
  link_search_paths: Array(400).fill(path)
}]}))
"#,
    )
    .unwrap();

    let cc = if cfg!(windows) { "cl" } else { "cc" };
    moon_cmd(&dir)
        .env("MOON_CC", cc)
        .env_remove("MOON_AR")
        .args(["run", "main", "--target", "native"])
        .assert()
        .success()
        .stdout_eq("1\n");

    let build = dir.join("_build/native/debug/build");
    let archive = if cfg!(windows) {
        "liblib.lib.rsp"
    } else {
        "liblib.a.rsp"
    };
    for rsp in [
        build.join("lib").join(archive),
        build.join("main/main.exe.rsp"),
    ] {
        let content = std::fs::read_to_string(&rsp).unwrap();
        assert!(content.encode_utf16().count() > 32_767, "{rsp:?}");
    }
}
