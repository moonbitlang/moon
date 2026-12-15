// moon: The build system and package manager for MoonBit.
// Copyright (C) 2026 International Digital Economy Academy
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND,
// either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//
// For inquiries, you can contact us via e-mail at jichuruanjian@idea.edu.cn.

//! Package manifest migrations and pending deprecations run with the real compiler.
//! Other cases use a stand-in `moonc` to control diagnostics across backends,
//! writes, rounds, and failures.

mod manifest;

use super::*;

#[test]
fn fix_migrates_pending_deprecated_aliases() {
    // Given an alias whose pending deprecation is silent during ordinary checks.
    // This E2E scenario requires a compiler with warning 99 support.
    let dir = TestDir::new_empty();
    let source = r#"struct Box(Int)

#alias(of, pending_deprecated)
pub fn Box::from_int(x : Int) -> Box {
  Box(x)
}

pub fn uses() -> Int {
  let b = Box::of(1)
  b.0
}
"#;
    std::fs::write(dir.join("moon.mod"), "name = \"u/p\"\n").unwrap();
    std::fs::write(dir.join("moon.pkg"), "").unwrap();
    std::fs::write(dir.join("a.mbt"), source).unwrap();
    moon_cmd(&dir)
        .args(["check", "--quiet"])
        .assert()
        .success()
        .stdout_eq("")
        .stderr_eq("");

    // An explicit opt-out leaves the pending-deprecated call intact.
    moon_cmd(&dir)
        .args(["fix", "--warn-list", "-99"])
        .assert()
        .success()
        .stdout_eq("")
        .stderr_eq("No fixes to apply\n");
    assert_eq!(std::fs::read_to_string(dir.join("a.mbt")).unwrap(), source);

    // By default, fix enables the warning and applies the compiler's rename.
    moon_cmd(&dir)
        .arg("fix")
        .assert()
        .success()
        .stdout_eq("a.mbt:9:16: Use `from_int` instead of the deprecated `of`\n")
        .stderr_eq("Applied 1 fix to 1 file\n");
    assert_eq!(
        std::fs::read_to_string(dir.join("a.mbt")).unwrap(),
        source.replace("Box::of(1)", "Box::from_int(1)")
    );
    moon_cmd(&dir)
        .args(["check", "--warn-list", "+99", "--quiet"])
        .assert()
        .success()
        .stdout_eq("")
        .stderr_eq("");
}

#[test]
fn fix_applies_real_compiler_suggestions() {
    // Given a real project rejected for unused mutability, the installed
    // compiler must supply the fix instead of a canned diagnostic.
    let dir = TestDir::new_empty();
    let source = "test {\n  let mut x = 1\n  inspect(x, content=\"1\")\n}\n";
    let fixed = "test {\n  let x = 1\n  inspect(x, content=\"1\")\n}\n";
    std::fs::write(dir.join("moon.mod"), "name = \"u/p\"\n").unwrap();
    std::fs::write(dir.join("moon.pkg"), "").unwrap();
    std::fs::write(dir.join("a.mbt"), source).unwrap();
    moon_cmd(&dir)
        .args(["check", "--no-render"])
        .assert()
        .failure()
        .stdout_eq(snapbox::str![[r#"
[..]/a.mbt:2:11-2:12 [E0015] Error Warning (unused_mut): The mutability of 'x' is never used, try remove `mut`.

"#]])
        .stderr_eq("Error: failed when checking project\n");

    // Preview the compiler's edit without changing the source.
    moon_cmd(&dir)
        .args(["fix", "--diff"])
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
--- a/a.mbt
+++ b/a.mbt
@@ -1,4 +1,4 @@
 test {
-  let mut x = 1
+  let x = 1
   inspect(x, content="1")
 }

"#]])
        .stderr_eq("Would apply 1 fix to 1 file\n");
    assert_eq!(std::fs::read_to_string(dir.join("a.mbt")).unwrap(), source);

    // Applying it must produce the expected source and pass a fresh check.
    moon_cmd(&dir)
        .arg("fix")
        .assert()
        .success()
        .stdout_eq("a.mbt:2:3: Remove `mut`\n")
        .stderr_eq("Applied 1 fix to 1 file\n");
    assert_eq!(std::fs::read_to_string(dir.join("a.mbt")).unwrap(), fixed);
    moon_cmd(&dir)
        .args(["check", "--quiet"])
        .assert()
        .success()
        .stdout_eq("")
        .stderr_eq("");

    // Once fixed, repeating the workflow must leave the file intact.
    moon_cmd(&dir)
        .arg("fix")
        .assert()
        .success()
        .stdout_eq("")
        .stderr_eq("No fixes to apply\n");
    assert_eq!(std::fs::read_to_string(dir.join("a.mbt")).unwrap(), fixed);
}

/// The stand-in moonc, compiled once per test process.
static FAKE_MOONC: std::sync::LazyLock<PathBuf> = std::sync::LazyLock::new(|| {
    let moonc = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "fix-moonc-{}{}",
        std::process::id(),
        std::env::consts::EXE_SUFFIX
    ));
    snapbox::cmd::Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fix_moonc.rs"))
        .args(["--edition", "2021", "-o"])
        .arg(&moonc)
        .assert()
        .success();
    moonc
});

/// A project with one package at its root holding `files`, and the stand-in
/// moonc. `files` maps each name to its content; a `F.diagnostics` file holds
/// the canned diagnostics of `F` (see the fixture).
fn project(files: &[(&str, &str)]) -> (TestDir, PathBuf) {
    let dir = TestDir::new_empty();
    let project = dir.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("moon.mod"), "name = \"u/p\"\n").unwrap();
    std::fs::write(project.join("moon.pkg"), "").unwrap();
    for (name, content) in files {
        let path = project.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    (dir, FAKE_MOONC.clone())
}

fn fix_cmd(dir: &TestDir, moonc: &Path) -> snapbox::cmd::Command {
    moon_cmd(dir)
        .current_dir(dir.join("project"))
        .env("MOONC_OVERRIDE", moonc)
        .arg("fix")
}

fn read_file(dir: &TestDir, name: &str) -> String {
    std::fs::read_to_string(dir.join("project").join(name)).unwrap()
}

/// An unused-`mut` diagnostic proposing to remove `mut` from `let mut x` on
/// line `line`, reported while the file still contains `let mut x`. Its level
/// is error, as moonc reports unused `mut` by default: fixes of errors apply.
fn unused_mut(target: &str, line: u32) -> String {
    format!(
        r#"{target}|let mut x|{{"$message_type":"diagnostic","level":"error","error_code":15,"path":"$FILE","loc":"{line}:11-{line}:12","message":"unused mut","fixes":[{{"title":"Remove `mut`","edits":[{{"path":"$FILE","loc":"{line}:3-{line}:11","expect":"let mut ","new_text":"let "}}]}}]}}"#
    )
}

const UNUSED_MUT_SOURCE: &str = "fn f() -> Int {\n  let mut x = 1\n  x\n}\n";
const FIXED_SOURCE: &str = "fn f() -> Int {\n  let x = 1\n  x\n}\n";

#[cfg(windows)]
#[test]
fn fix_displays_relative_paths_from_a_differently_cased_working_directory() {
    let (dir, moonc) = project(&[
        ("a.mbt", UNUSED_MUT_SOURCE),
        ("a.mbt.diagnostics", &unused_mut("*", 2)),
    ]);
    fix_cmd(&dir, &moonc)
        .current_dir(dir.join("project").to_str().unwrap().to_uppercase())
        .assert()
        .success()
        .stdout_eq("a.mbt:2:3: Remove `mut`\n");
    assert_eq!(read_file(&dir, "a.mbt"), FIXED_SOURCE);
}

#[test]
fn fix_file_selector_only_changes_the_selected_file() {
    let (dir, moonc) = project(&[
        ("a.mbt", UNUSED_MUT_SOURCE),
        ("a.mbt.diagnostics", &unused_mut("*", 2)),
        ("b.mbt", UNUSED_MUT_SOURCE),
        ("b.mbt.diagnostics", &unused_mut("*", 2)),
    ]);
    fix_cmd(&dir, &moonc)
        .arg("a.mbt")
        .assert()
        .success()
        .stdout_eq("a.mbt:2:3: Remove `mut`\n");
    assert_eq!(read_file(&dir, "a.mbt"), FIXED_SOURCE);
    assert_eq!(read_file(&dir, "b.mbt"), UNUSED_MUT_SOURCE);
}

#[test]
fn fix_supports_markdown_and_standalone_file_selectors() {
    // The library check must succeed so its Markdown check can run.
    let warning = unused_mut("*", 2).replace("\"level\":\"error\"", "\"level\":\"warning\"");
    for (name, source, fixed, line) in [
        (
            "a.mbt.md",
            format!("```mbt\n{UNUSED_MUT_SOURCE}```\n"),
            format!("```mbt\n{FIXED_SOURCE}```\n"),
            3,
        ),
        (
            "a.mbtx",
            UNUSED_MUT_SOURCE.to_owned(),
            FIXED_SOURCE.to_owned(),
            2,
        ),
    ] {
        let (dir, moonc) = project(&[
            (name, &source),
            (&format!("{name}.diagnostics"), &unused_mut("*", line)),
            ("other.mbt", UNUSED_MUT_SOURCE),
            ("other.mbt.diagnostics", &warning),
        ]);
        fix_cmd(&dir, &moonc)
            .arg(name)
            .assert()
            .success()
            .stdout_eq(format!("{name}:{line}:3: Remove `mut`\n"));
        assert_eq!(read_file(&dir, name), fixed);
        assert_eq!(read_file(&dir, "other.mbt"), UNUSED_MUT_SOURCE);
    }
}

#[test]
fn fix_package_selector_does_not_edit_checked_dependencies() {
    let warning = unused_mut("*", 2).replace("\"level\":\"error\"", "\"level\":\"warning\"");
    let (dir, moonc) = project(&[
        ("dep/moon.pkg", ""),
        ("dep/a.mbt", UNUSED_MUT_SOURCE),
        ("dep/a.mbt.diagnostics", &warning),
        ("selected/moon.pkg", "import { \"u/p/dep\" }\n"),
        ("selected/a.mbt", UNUSED_MUT_SOURCE),
        ("selected/a.mbt.diagnostics", &unused_mut("*", 2)),
    ]);
    fix_cmd(&dir, &moonc)
        .arg("selected")
        .assert()
        .success()
        .stdout_eq("selected/a.mbt:2:3: Remove `mut`\n");
    assert_eq!(read_file(&dir, "selected/a.mbt"), FIXED_SOURCE);
    assert_eq!(read_file(&dir, "dep/a.mbt"), UNUSED_MUT_SOURCE);
}

#[cfg(unix)]
#[test]
fn fix_skips_explicit_standalone_symlinks() {
    use std::os::unix::fs::symlink;

    for (alias, target) in [
        ("alias.mbtx", "source.mbt"),
        ("alias.mbt", "nested/source.mbt"),
    ] {
        let (dir, moonc) = project(&[
            (target, UNUSED_MUT_SOURCE),
            (&format!("{alias}.diagnostics"), &unused_mut("*", 2)),
        ]);
        // Exercise explicit .mbtx mode and the .mbt fallback outside a project.
        std::fs::remove_file(dir.join("project/moon.mod")).unwrap();
        std::fs::remove_file(dir.join("project/moon.pkg")).unwrap();
        symlink(target, dir.join("project").join(alias)).unwrap();
        fix_cmd(&dir, &moonc)
            .arg(alias)
            .assert()
            .success()
            .stdout_eq("")
            .stderr_eq(format!(
                "Warning: skipping source symlink `{alias}`\nNo fixes to apply\n"
            ));
        assert_eq!(read_file(&dir, target), UNUSED_MUT_SOURCE);
        assert_eq!(
            std::fs::read_link(dir.join("project").join(alias)).unwrap(),
            PathBuf::from(target)
        );
    }
}

#[cfg(unix)]
#[test]
fn fix_skips_explicit_project_symlinks_without_selecting_their_targets() {
    use std::os::unix::fs::symlink;

    for target in ["source.mbt", "backing/source.mbt", "../external.mbt"] {
        let (dir, moonc) = project(&[
            (target, UNUSED_MUT_SOURCE),
            (&format!("{target}.diagnostics"), &unused_mut("*", 2)),
            ("alias.mbt.diagnostics", &unused_mut("*", 2)),
            ("other.mbt", UNUSED_MUT_SOURCE),
            ("other.mbt.diagnostics", &unused_mut("*", 2)),
            ("backing/moon.pkg", ""),
        ]);
        symlink(target, dir.join("project/alias.mbt")).unwrap();
        fix_cmd(&dir, &moonc)
            .arg("alias.mbt")
            .assert()
            .success()
            .stdout_eq("")
            .stderr_eq("Warning: skipping source symlink `alias.mbt`\nNo fixes to apply\n");
        assert_eq!(read_file(&dir, target), UNUSED_MUT_SOURCE);
        assert_eq!(read_file(&dir, "other.mbt"), UNUSED_MUT_SOURCE);

        // Skipping one selector must not discard other explicit selectors.
        fix_cmd(&dir, &moonc)
            .args(["alias.mbt", "other.mbt"])
            .assert()
            .success()
            .stdout_eq("other.mbt:2:3: Remove `mut`\n")
            .stderr_eq(snapbox::str![[r#"
Warning: skipping source symlink `alias.mbt`
Applied 1 fix to 1 file
...
"#]]);
        assert_eq!(read_file(&dir, target), UNUSED_MUT_SOURCE);
        assert_eq!(read_file(&dir, "other.mbt"), FIXED_SOURCE);
        assert_eq!(
            std::fs::read_link(dir.join("project/alias.mbt")).unwrap(),
            PathBuf::from(target)
        );
    }
}

#[cfg(unix)]
#[test]
fn fix_skips_discovered_symlinks_including_diff_previews() {
    use std::os::unix::fs::symlink;

    for target in ["source.txt", "backing/source.txt", "../external.txt"] {
        let (dir, moonc) = project(&[
            (target, UNUSED_MUT_SOURCE),
            ("alias.mbt.diagnostics", &unused_mut("*", 2)),
            ("backing/moon.pkg", ""),
        ]);
        symlink(target, dir.join("project/alias.mbt")).unwrap();
        for flags in [vec![], vec!["."], vec!["--diff"]] {
            fix_cmd(&dir, &moonc)
                .args(flags)
                .assert()
                .success()
                .stdout_eq("")
                .stderr_eq(snapbox::str![[r#"
No fixes to apply
Skipped 1 fix (run with `--verbose` to see why)
...
"#]]);
            assert_eq!(read_file(&dir, target), UNUSED_MUT_SOURCE);
        }
        fix_cmd(&dir, &moonc)
            .arg("--verbose")
            .assert()
            .success()
            .stdout_eq("")
            .stderr_eq(snapbox::str![[r#"
...
skipped fix `Remove `mut`` at alias.mbt:2:3: the source file is a symlink
No fixes to apply
Skipped 1 fix
...
"#]]);
        assert_eq!(
            std::fs::read_link(dir.join("project/alias.mbt")).unwrap(),
            PathBuf::from(target)
        );
    }
}

#[cfg(unix)]
#[test]
fn fix_allows_directory_aliases() {
    let (dir, moonc) = project(&[
        ("a.mbt", UNUSED_MUT_SOURCE),
        ("a.mbt.diagnostics", &unused_mut("*", 2)),
    ]);
    std::os::unix::fs::symlink("project", dir.join("alias")).unwrap();
    fix_cmd(&dir, &moonc)
        .current_dir(dir.join("alias"))
        .arg("../alias")
        .assert()
        .success()
        .stdout_eq("a.mbt:2:3: Remove `mut`\n");
    assert_eq!(read_file(&dir, "a.mbt"), FIXED_SOURCE);
}

#[test]
fn fix_prebuild_failure_is_not_a_successful_fix_run() {
    let (dir, moonc) = project(&[
        ("a.mbt", UNUSED_MUT_SOURCE),
        ("a.mbt.diagnostics", &unused_mut("*", 2)),
    ]);
    let command = if cfg!(windows) {
        "cmd /c exit 7"
    } else {
        "exit 7"
    };
    std::fs::write(dir.join("project/moon.pkg"), format!(
        "rule(name: \"fail\", command: {command:?})\ndev_build(rule: \"fail\", input: \"a.mbt\", output: \"generated.mbt\")\n"
    )).unwrap();
    fix_cmd(&dir, &moonc)
        .env_remove("MOON_IGNORE_PREBUILD")
        .assert()
        .failure()
        .stdout_eq("");
    assert_eq!(read_file(&dir, "a.mbt"), UNUSED_MUT_SOURCE);
}

#[test]
fn fix_stops_on_compiler_failure_and_reports_completed_rounds() {
    let (dir, moonc) = project(&[
        ("a.mbt", UNUSED_MUT_SOURCE),
        ("a.mbt.diagnostics", &unused_mut("*", 2)),
    ]);
    fix_cmd(&dir, &moonc)
        .env("FIX_MOONC_FAIL_WHEN", "let x = 1")
        .assert()
        .failure()
        .stdout_eq("a.mbt:2:3: Remove `mut`\n")
        .stderr_eq(snapbox::str![[r#"
...
Applied 1 fix to 1 file
...
"#]]);
    assert_eq!(read_file(&dir, "a.mbt"), FIXED_SOURCE);
}

#[test]
fn fix_does_not_mix_compiler_errors_with_another_tasks_execution_failure() {
    let (dir, moonc) = project(&[
        ("a.mbt", UNUSED_MUT_SOURCE),
        ("a.mbt.diagnostics", &unused_mut("*", 2)),
        ("broken/moon.pkg", ""),
        ("broken/b.mbt", "fn broken() -> Unit {}\n"),
    ]);
    fix_cmd(&dir, &moonc)
        .env("FIX_MOONC_FAIL_WHEN", "fn broken")
        .assert()
        .failure()
        .stdout_eq("");
    assert_eq!(read_file(&dir, "a.mbt"), UNUSED_MUT_SOURCE);
}

#[test]
fn fix_write_failure_stops_the_batch_and_reports_partial_progress() {
    let (dir, moonc) = project(&[
        ("a.mbt", UNUSED_MUT_SOURCE),
        ("a.mbt.diagnostics", &unused_mut("*", 2)),
        ("b.mbt", UNUSED_MUT_SOURCE),
        ("b.mbt.diagnostics", &unused_mut("*", 2)),
        ("c.mbt", UNUSED_MUT_SOURCE),
        ("c.mbt.diagnostics", &unused_mut("*", 2)),
    ]);
    let path = dir.join("project/b.mbt");
    let permissions = std::fs::metadata(&path).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    std::fs::set_permissions(&path, readonly).unwrap();
    let result = fix_cmd(&dir, &moonc).assert();
    std::fs::set_permissions(path, permissions).unwrap();
    result
        .failure()
        .stdout_eq("a.mbt:2:3: Remove `mut`\n")
        .stderr_eq(snapbox::str![[r#"
Error: failed to fix `[..]b.mbt`: [..]
Applied 1 fix to 1 file

"#]]);
    assert_eq!(read_file(&dir, "a.mbt"), FIXED_SOURCE);
    assert_eq!(read_file(&dir, "b.mbt"), UNUSED_MUT_SOURCE);
    assert_eq!(read_file(&dir, "c.mbt"), UNUSED_MUT_SOURCE);
}

#[cfg(unix)]
#[test]
fn fix_does_not_apply_diagnostics_from_an_interrupted_check() {
    use std::os::unix::process::CommandExt;

    let (dir, moonc) = project(&[
        ("a.mbt", UNUSED_MUT_SOURCE),
        ("a.mbt.diagnostics", &unused_mut("*", 2)),
    ]);
    // Ctrl-C targets the foreground process group. Isolate this command so
    // the fixture can interrupt it without signalling the test runner.
    // Signalling only the compiler is different: a waiting shell can turn
    // SIGINT into exit 130, which n2 reports as an ordinary failure.
    let checked = dir.join("checked-sources.txt");
    let mut cmd = moon_process_cmd(&dir);
    cmd.process_group(0)
        .current_dir(dir.join("project"))
        .env("MOONC_OVERRIDE", moonc)
        .env("FIX_MOONC_CHECKED_SOURCES", &checked)
        .env("FIX_MOONC_INTERRUPT_GROUP", "1")
        .arg("fix");
    snapbox::cmd::Command::from_std(cmd)
        .assert()
        .failure()
        .stdout_eq("");
    assert!(
        std::fs::read_to_string(checked)
            .unwrap()
            .contains(UNUSED_MUT_SOURCE)
    );
    assert_eq!(read_file(&dir, "a.mbt"), UNUSED_MUT_SOURCE);
}

#[test]
fn fix_checks_the_final_contents_at_the_round_limit() {
    let diagnostics = (0..4).map(|n| format!(
        r#"*|step{n}|{{"level":"warning","error_code":1,"path":"$FILE","loc":"1:5-1:10","message":"next step","fixes":[{{"title":"Next step","edits":[{{"path":"$FILE","loc":"1:5-1:10","expect":"step{n}","new_text":"step{}"}}]}}]}}"#, n + 1
    )).collect::<Vec<_>>().join("\n");
    let (dir, moonc) = project(&[
        ("a.mbt", "let step0 = 0\n"),
        ("a.mbt.diagnostics", &diagnostics),
    ]);
    let log = dir.join("checked-sources.txt");
    fix_cmd(&dir, &moonc).env("FIX_MOONC_CHECKED_SOURCES", &log).assert().success()
        .stdout_eq("a.mbt:1:5: Next step\na.mbt:1:5: Next step\na.mbt:1:5: Next step\na.mbt:1:5: Next step\n")
        .stderr_eq("Applied 4 fixes to 1 file\n");
    assert_eq!(read_file(&dir, "a.mbt"), "let step4 = 0\n");
    assert!(
        std::fs::read_to_string(log)
            .unwrap()
            .contains("let step4 = 0")
    );
}

#[test]
fn fix_excludes_prebuild_outputs_in_every_round() {
    for extension in ["mbt", "mbt.md"] {
        for (exists, prefix, ignore_prebuild) in [
            (false, "", false),
            (true, "./", false),
            (true, "../project/", false),
            (true, "../project/", true),
        ] {
            let generated = format!("generated.{extension}");
            let source = if extension == "mbt.md" {
                format!("```mbt\n{UNUSED_MUT_SOURCE}```\n")
            } else {
                UNUSED_MUT_SOURCE.to_owned()
            };
            let (dir, moonc) = project(&[
                ("a.mbt", UNUSED_MUT_SOURCE),
                ("a.mbt.diagnostics", &unused_mut("*", 2)),
                ("input.txt", &source),
                (
                    &format!("{generated}.diagnostics"),
                    &unused_mut("*", if extension == "mbt.md" { 3 } else { 2 }),
                ),
            ]);
            let command = format!("\"{}\" copy $input $output", moonc.display());
            std::fs::write(
                dir.join("project/moon.pkg"),
                format!(
                    "rule(name: \"generate\", command: {command:?})\ndev_build(rule: \"generate\", input: \"input.txt\", output: \"{prefix}{generated}\")\n"
                ),
            )
            .unwrap();
            if exists {
                std::fs::write(dir.join("project").join(&generated), &source).unwrap();
            }

            // Fixing the authored source causes another round to rediscover
            // the generated output, even when it did not exist at startup.
            let mut command = fix_cmd(&dir, &moonc).env_remove("MOON_IGNORE_PREBUILD");
            if ignore_prebuild {
                command = command.env("MOON_IGNORE_PREBUILD", "1");
            }
            command
                .assert()
                .success()
                .stdout_eq(snapbox::str![[r#"
a.mbt:2:3: Remove `mut`

"#]])
                .stderr_eq(snapbox::str![[r#"
Applied 1 fix to 1 file
Skipped 1 fix (run with `--verbose` to see why)
...
"#]]);
            assert_eq!(read_file(&dir, "a.mbt"), FIXED_SOURCE);
            assert_eq!(read_file(&dir, &generated), source);

            let mut command = fix_cmd(&dir, &moonc)
                .env_remove("MOON_IGNORE_PREBUILD")
                .arg("--diff");
            if ignore_prebuild {
                command = command.env("MOON_IGNORE_PREBUILD", "1");
            }
            command
                .assert()
                .success()
                .stdout_eq(snapbox::str![""])
                .stderr_eq(snapbox::str![[r#"
No fixes to apply
Skipped 1 fix (run with `--verbose` to see why)

"#]]);
            assert_eq!(read_file(&dir, &generated), source);
        }
    }
}

#[test]
fn fix_excludes_outputs_declared_by_another_package() {
    let (dir, moonc) = project(&[
        ("a.mbt", UNUSED_MUT_SOURCE),
        ("a.mbt.diagnostics", &unused_mut("*", 2)),
        ("input.txt", UNUSED_MUT_SOURCE),
        ("consumer/moon.pkg", ""),
        ("consumer/generated.mbt", UNUSED_MUT_SOURCE),
        ("consumer/generated.mbt.diagnostics", &unused_mut("*", 2)),
    ]);
    let command = format!("\"{}\" copy $input $output", moonc.display());
    std::fs::write(
        dir.join("project/moon.pkg"),
        format!(
            "rule(name: \"generate\", command: {command:?})\ndev_build(rule: \"generate\", input: \"input.txt\", output: \"consumer/generated.mbt\")\n"
        ),
    )
    .unwrap();
    // Ownership comes from all local declarations, including a generator in
    // another package that is not going to run during this check.
    fix_cmd(&dir, &moonc)
        .env("MOON_IGNORE_PREBUILD", "1")
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
a.mbt:2:3: Remove `mut`

"#]])
        .stderr_eq(snapbox::str![[r#"
Applied 1 fix to 1 file
Skipped 1 fix (run with `--verbose` to see why)
...
"#]]);
    assert_eq!(read_file(&dir, "a.mbt"), FIXED_SOURCE);
    assert_eq!(read_file(&dir, "consumer/generated.mbt"), UNUSED_MUT_SOURCE);
}

#[cfg(unix)]
#[test]
fn fix_excludes_symlink_aliases_of_prebuild_outputs() {
    let (dir, moonc) = project(&[
        ("generated.mbt", UNUSED_MUT_SOURCE),
        ("alias.mbt.diagnostics", &unused_mut("*", 2)),
    ]);
    std::os::unix::fs::symlink("generated.mbt", dir.join("project/alias.mbt")).unwrap();
    std::fs::write(dir.join("project/moon.pkg"),
        "rule(name: \"unused\", command: \"false\")\ndev_build(rule: \"unused\", input: \"input.txt\", output: \"generated.mbt\")\n"
    ).unwrap();
    fix_cmd(&dir, &moonc)
        .env("MOON_IGNORE_PREBUILD", "1")
        .assert()
        .success()
        .stdout_eq("");
    assert_eq!(read_file(&dir, "generated.mbt"), UNUSED_MUT_SOURCE);
}

#[test]
fn fix_applies_proposed_fixes_and_lists_them() {
    // Given a file whose check proposes removing an unused `mut`,
    let (dir, moonc) = project(&[
        ("a.mbt", UNUSED_MUT_SOURCE),
        ("a.mbt.diagnostics", &unused_mut("*", 2)),
    ]);
    // when running `moon fix`, the fix is written and listed on stdout. The
    // second round's check reports nothing, so nothing remains.
    fix_cmd(&dir, &moonc)
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
a.mbt:2:3: Remove `mut`

"#]])
        .stderr_eq(snapbox::str![[r#"
Applied 1 fix to 1 file

"#]]);
    assert_eq!(read_file(&dir, "a.mbt"), FIXED_SOURCE);

    // Running again finds nothing to fix.
    fix_cmd(&dir, &moonc)
        .assert()
        .success()
        .stdout_eq(snapbox::str![""])
        .stderr_eq(snapbox::str![[r#"
No fixes to apply

"#]]);
}

#[test]
fn fix_diff_prints_the_changes_without_writing_them() {
    let (dir, moonc) = project(&[
        ("a.mbt", UNUSED_MUT_SOURCE),
        ("a.mbt.diagnostics", &unused_mut("*", 2)),
    ]);
    fix_cmd(&dir, &moonc)
        .arg("--diff")
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
--- a/a.mbt
+++ b/a.mbt
@@ -1,4 +1,4 @@
 fn f() -> Int {
-  let mut x = 1
+  let x = 1
   x
 }

"#]])
        .stderr_eq(snapbox::str![[r#"
Would apply 1 fix to 1 file

"#]]);
    assert_eq!(read_file(&dir, "a.mbt"), UNUSED_MUT_SOURCE);
}

#[test]
fn fix_skips_the_whole_proposal_when_one_edit_differs_by_a_tab() {
    // Both ranges are valid. Only the first still matches the proposed text.
    let source = "let mut x = 1\nlet\tmut y = 2\n";
    let diagnostic = serde_json::json!({
        "$message_type": "diagnostic", "level": "warning", "error_code": 15,
        "path": "$FILE", "loc": "1:1-1:8", "message": "unused mut",
        "fixes": [{"title": "Remove both", "edits": [
            {"path": "$FILE", "loc": "1:1-1:8", "expect": "let mut", "new_text": "let"},
            {"path": "$FILE", "loc": "2:1-2:8", "expect": "let mut", "new_text": "let"}
        ]}]
    });
    let (dir, moonc) = project(&[
        ("a.mbt", source),
        ("a.mbt.diagnostics", &format!("*|mut x|{diagnostic}")),
    ]);
    fix_cmd(&dir, &moonc)
        .arg("--verbose")
        .assert()
        .success()
        .stdout_eq("")
        .stderr_eq(snapbox::str![[r#"
...
skipped fix `Remove both` at a.mbt:1:1: the file does not read as the fix expects
No fixes to apply
Skipped 1 fix
...
"#]]);
    assert_eq!(read_file(&dir, "a.mbt"), source);
}

#[test]
fn fix_applies_a_multiline_edit_only_with_matching_line_endings() {
    // The compiler proposes the same CRLF range for two otherwise identical files.
    let diagnostic = serde_json::json!({
        "$message_type": "diagnostic", "level": "warning", "error_code": 15,
        "path": "$FILE", "loc": "2:3-3:8", "message": "unused mut",
        "fixes": [{"title": "Remove mut", "edits": [{
            "path": "$FILE", "loc": "2:3-3:8", "expect": "let\r\n    mut", "new_text": "let"
        }]}]
    });
    let proposal = format!("*|mut x|{diagnostic}");
    let lf = "fn f() -> Int {\n  let\n    mut x = 1\n  x\n}\n";
    let (dir, moonc) = project(&[
        ("crlf.mbt", &lf.replace('\n', "\r\n")),
        ("crlf.mbt.diagnostics", &proposal),
        ("lf.mbt", lf),
        ("lf.mbt.diagnostics", &proposal),
    ]);
    fix_cmd(&dir, &moonc)
        .arg("--verbose")
        .assert()
        .success()
        .stdout_eq("crlf.mbt:2:3: Remove mut\n")
        .stderr_eq(snapbox::str![[r#"
...
skipped fix `Remove mut` at lf.mbt:2:3: the file does not read as the fix expects
Applied 1 fix to 1 file
Skipped 1 fix
...
"#]]);
    assert_eq!(
        read_file(&dir, "crlf.mbt"),
        FIXED_SOURCE.replace('\n', "\r\n")
    );
    assert_eq!(read_file(&dir, "lf.mbt"), lf);
}

#[test]
fn fix_skips_fixes_that_do_not_match_the_files() {
    // Given fixes that fail the driver checks: one whose range no longer
    // reads its expected text, one that would join `return` and `C`, and one
    // in a file with a lone CR line break, where moonc's lines may differ.
    let stale = r#"*||{"$message_type":"diagnostic","level":"warning","error_code":1,"path":"$FILE","loc":"1:1-1:2","message":"stale","fixes":[{"title":"Stale","edits":[{"path":"$FILE","loc":"1:1-1:4","expect":"let","new_text":"var"}]}]}"#;
    let joins = r#"*||{"$message_type":"diagnostic","level":"warning","error_code":1,"path":"$FILE","loc":"2:3-2:15","message":"qualified","fixes":[{"title":"Drop the package","edits":[{"path":"$FILE","loc":"2:9-2:14","expect":"@pkg.","new_text":""}]}]}"#;
    let (dir, moonc) = project(&[
        ("stale.mbt", "fn s() -> Unit { () }\n"),
        ("stale.mbt.diagnostics", stale),
        ("joins.mbt", "fn j() -> Unit {\n  return@pkg.C\n}\n"),
        ("joins.mbt.diagnostics", joins),
        ("cr.mbt", "fn f() -> Int {\r  let mut x = 1\n  x\n}\n"),
        ("cr.mbt.diagnostics", &unused_mut("*", 2)),
    ]);
    // When running `moon fix --verbose`, no file changes and each skip says
    // why.
    fix_cmd(&dir, &moonc)
        .arg("--verbose")
        .assert()
        .success()
        .stdout_eq(snapbox::str![""])
        .stderr_eq(snapbox::str![[r#"
...
skipped fix `Drop the package` at joins.mbt:2:9: the fix would join two tokens
skipped fix `Remove `mut`` at cr.mbt:2:3: the file has a line break other than LF or CRLF, or a line too long
skipped fix `Stale` at stale.mbt:1:1: the file does not read as the fix expects
No fixes to apply
Skipped 3 fixes
...
"#]]);
    assert_eq!(read_file(&dir, "stale.mbt"), "fn s() -> Unit { () }\n");
    assert_eq!(
        read_file(&dir, "joins.mbt"),
        "fn j() -> Unit {\n  return@pkg.C\n}\n"
    );
    assert_eq!(
        read_file(&dir, "cr.mbt"),
        "fn f() -> Int {\r  let mut x = 1\n  x\n}\n"
    );
}

#[test]
fn fix_applies_a_fix_only_if_every_backend_compiling_the_file_proposes_it() {
    // Given a fix that only the js check proposes, in a file every backend
    // compiles, and another in a file only js compiles,
    let (dir, moonc) = project(&[
        ("a.mbt", UNUSED_MUT_SOURCE),
        ("a.mbt.diagnostics", &unused_mut("js", 2)),
        ("b.js.mbt", UNUSED_MUT_SOURCE.replace("f()", "g()").as_str()),
        ("b.js.mbt.diagnostics", &unused_mut("js", 2)),
    ]);
    // checking js and wasm-gc applies only the second: wasm-gc compiles
    // `a.mbt` without proposing its fix, and does not compile `b.js.mbt`.
    fix_cmd(&dir, &moonc)
        .args(["--target", "js,wasm-gc", "--verbose"])
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
b.js.mbt:2:3: Remove `mut`

"#]])
        .stderr_eq(snapbox::str![[r#"
...
skipped fix `Remove `mut`` at a.mbt:2:3: not proposed by every target backend that compiles the file
Applied 1 fix to 1 file
Skipped 1 fix
...
"#]]);
    assert_eq!(read_file(&dir, "a.mbt"), UNUSED_MUT_SOURCE);

    // Checking js alone applies the first as well.
    fix_cmd(&dir, &moonc)
        .args(["--target", "js"])
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
a.mbt:2:3: Remove `mut`

"#]]);
    assert_eq!(read_file(&dir, "a.mbt"), FIXED_SOURCE);
}

#[test]
fn fix_runs_rounds_until_no_fix_applies() {
    // Given a file whose check proposes replacing `var x` by `let mut x`,
    // which then has an unused `mut`: the second round's check, which sees
    // the first fix, proposes removing it.
    let var = r#"*|var x|{"$message_type":"diagnostic","level":"warning","error_code":1,"path":"$FILE","loc":"2:3-2:6","message":"var","fixes":[{"title":"Replace `var` with `let mut`","edits":[{"path":"$FILE","loc":"2:3-2:7","expect":"var ","new_text":"let mut "}]}]}"#;
    let (dir, moonc) = project(&[
        ("a.mbt", "fn f() -> Int {\n  var x = 1\n  x\n}\n"),
        (
            "a.mbt.diagnostics",
            &format!("{var}\n{}\n", unused_mut("*", 2)),
        ),
    ]);
    // Preview covers only the first round, even when applying it would expose
    // another fix. Neither preview nor dry-run changes source contents.
    fix_cmd(&dir, &moonc)
        .arg("--diff")
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
--- a/a.mbt
+++ b/a.mbt
@@ -1,4 +1,4 @@
 fn f() -> Int {
-  var x = 1
+  let mut x = 1
   x
 }

"#]])
        .stderr_eq("Would apply 1 fix to 1 file\n");
    fix_cmd(&dir, &moonc).arg("--dry-run").assert().success();
    assert_eq!(
        read_file(&dir, "a.mbt"),
        "fn f() -> Int {\n  var x = 1\n  x\n}\n"
    );
    fix_cmd(&dir, &moonc)
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
a.mbt:2:3: Replace `var` with `let mut`
a.mbt:2:3: Remove `mut`

"#]])
        .stderr_eq(snapbox::str![[r#"
Applied 2 fixes to 1 file

"#]]);
    assert_eq!(read_file(&dir, "a.mbt"), FIXED_SOURCE);
}
