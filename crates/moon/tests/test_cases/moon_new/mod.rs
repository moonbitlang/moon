use expect_test::expect_file;

use super::*;
use std::path::Path;

// Helpers: single-walk snapshot of layout and files
fn is_excluded(entry_name: &str) -> bool {
    matches!(entry_name, ".git" | "target" | ".DS_Store")
}

fn snapshot_layout_and_files(root: &Path) -> String {
    let mut layout_items: Vec<String> = Vec::new();
    let mut file_items: Vec<(String, String)> = Vec::new();

    for entry in walkdir::WalkDir::new(root)
        .min_depth(1)
        .into_iter()
        .filter_map(Result::ok)
    {
        let path = entry.path();
        // top-level exclusion
        let first = path
            .strip_prefix(root)
            .ok()
            .and_then(|p| p.components().next())
            .and_then(|c| c.as_os_str().to_str())
            .unwrap_or("");
        if is_excluded(first) {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");

        if entry.file_type().is_symlink() {
            let rel_file = format!("./{}", rel);
            layout_items.push(rel_file.clone());
            let link_target = std::fs::read_link(path)
                .map(|target| format!("<symbolic link to {}>", target.display()))
                .unwrap_or_else(|_| "<symbolic link>".to_string());
            file_items.push((rel_file, format!("{}\n", link_target)));
        } else if entry.file_type().is_dir() {
            layout_items.push(format!("./{}/", rel.trim_end_matches('/')));
        } else {
            let rel_file = format!("./{}", rel);
            layout_items.push(rel_file.clone());
            if rel.eq_ignore_ascii_case("LICENSE") {
                // Skip LICENSE file content
                file_items.push((rel_file, "<LICENSE file content>\n".to_string()));
                continue;
            } else if rel.eq_ignore_ascii_case("Agents.md") {
                // Skip Agents.md file content
                file_items.push((rel_file, "<AGENTS.md file content>\n".to_string()));
                continue;
            }
            let mut content = read(path);
            if content.trim().is_empty() {
                content.clear();
            } else if !content.ends_with('\n') {
                content.push('\n');
            }
            file_items.push((rel_file, content));
        }
    }

    layout_items.sort();
    file_items.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = String::new();
    out.push_str("-- layout --\n");
    out.push_str(".\n");
    for item in layout_items {
        out.push_str(&item);
        out.push('\n');
    }
    out.push_str("\n-- files --\n");
    let file_count = file_items.len();
    for (index, (rel, content)) in file_items.into_iter().enumerate() {
        out.push_str(&format!("=== {} ===\n", rel));
        out.push_str(&content);
        if index + 1 < file_count {
            out.push('\n');
        }
    }

    out
}

#[test]
fn test_moon_run_main() {
    let dir = TestDir::new("moon_new/plain");
    check(
        get_stdout(&dir, ["run", "--target", "wasm-gc", "main"]),
        expect![[r#"
            Hello, world!
        "#]],
    );
}

#[test]
#[cfg(unix)]
fn test_moon_new() {
    let dir = TestDir::new_empty();
    get_stdout(
        &dir,
        ["new", "hello", "--user", "moonbitlang", "--name", "hello"],
    );
    check(
        get_stdout(
            &dir,
            [
                "-C",
                "./hello",
                "run",
                "--target",
                "wasm-gc",
                "--target-dir",
                "./hello/target",
                "cmd/main",
            ],
        ),
        expect![[r#"
            Hello
        "#]],
    );

    check(
        get_stdout(
            &dir,
            [
                "-C",
                "./hello",
                "run",
                "--target",
                "wasm-gc",
                "--target-dir",
                "./target",
                "cmd/main",
            ],
        ),
        expect![[r#"
            Hello
        "#]],
    );

    check(
        get_stdout(
            &dir,
            [
                "-C",
                "./hello",
                "run",
                "--target",
                "wasm-gc",
                "--target-dir",
                "./target",
                "cmd/main",
            ],
        ),
        expect![[r#"
            Hello
        "#]],
    );
}

#[test]
fn test_moon_new_allows_pkg_id_project_names() {
    let dir = TestDir::new_empty();
    let valid_names = ["pkg-A", "_", "__", "_pkg", "pkg-", "pkg_", "A1-_"];

    for (index, name) in valid_names.iter().enumerate() {
        let path = format!("good{index}");
        snapbox::cmd::Command::new(moon_bin())
            .current_dir(&dir)
            .args([
                "new",
                &path,
                "--user",
                "moonbitlang",
                &format!("--name={name}"),
            ])
            .assert()
            .success();
    }

    check(
        get_stdout(
            &dir.join("good0"),
            ["run", "--target", "wasm-gc", "cmd/main"],
        ),
        expect![[r#"
            Hello
        "#]],
    );
}

#[test]
fn test_moon_new_rejects_invalid_pkg_id_project_names() {
    let dir = TestDir::new_empty();
    let invalid_names = ["", "-", "--", "-pkg", "1pkg", "pkg.name", "pkg/name"];

    for (index, name) in invalid_names.iter().enumerate() {
        let path = format!("bad{index}");
        let args = vec![
            "new".to_string(),
            path.clone(),
            "--user".to_string(),
            "moonbitlang".to_string(),
            format!("--name={name}"),
        ];
        moon_cmd(&dir).args(args).assert().failure();
        assert!(!dir.join(path).exists());
    }
}

#[test]
fn test_moon_new_help_uses_the_sdk_generator_for_both_spellings() {
    let dir = TestDir::new_empty();
    let help = get_stdout(&dir, ["new", "--help"]);
    assert!(help.contains("--template"));
    assert_eq!(get_stdout(&dir, ["help", "new"]), help);
}

fn install_test_generator(dir: &TestDir) -> (PathBuf, PathBuf) {
    let toolchain = dir.join("sdk");
    let bin = toolchain.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("moon_new.wasm"), []).unwrap();
    let runner = dir.join(format!("new-runner{}", std::env::consts::EXE_SUFFIX));
    snapbox::cmd::Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/moon_new_runner.rs"))
        .arg("-o")
        .arg(&runner)
        .assert()
        .success();
    (toolchain, runner)
}

#[test]
fn test_moon_new_completion_uses_the_sdk_generator() {
    let dir = TestDir::new_empty();
    let (toolchain, runner) = install_test_generator(&dir);
    let generate = |shell, code| {
        let result = moon_cmd(&dir)
            .env("MOON_TOOLCHAIN_ROOT", &toolchain)
            .env("MOONRUN_OVERRIDE", &runner)
            .env("MOON_NEW_EXIT_CODE", code)
            .args(["shell-completion", "--shell", shell])
            .assert()
            .success();
        String::from_utf8(result.get_output().stdout.clone()).unwrap()
    };

    // The fixture uses a spelling unique to the SDK to detect hard-coded options.
    let zsh = generate("zsh", "0");
    assert!(zsh.contains("--sdk-template"));
    assert!(zsh.contains(":PATH:_files -/"));
    assert!(zsh.contains("--sdk-template=[Select a local template]: :_files -/"));
    for shell in ["bash", "elvish", "fish", "powershell"] {
        assert!(generate(shell, "0").contains("sdk-template"));
    }
    assert!(!zsh.contains("--completion-spec"));
    let legacy = generate("zsh", "2");
    assert!(legacy.contains("_moon"));
    assert!(!legacy.contains("--sdk-template"));
}

#[test]
fn test_moon_new_delegates_arguments_and_exit_status() {
    let dir = TestDir::new_empty();
    let (toolchain, runner) = install_test_generator(&dir);
    let workdir = dir.join("working directory");
    std::fs::create_dir(&workdir).unwrap();

    // A controlled runner checks the SDK artifact, both argument separators,
    // and effective -C directory. Its status and streams must pass through,
    // and the generator must receive its options unchanged.
    for code in [0, 37] {
        moon_cmd(&dir)
            .env("MOON_TOOLCHAIN_ROOT", &toolchain)
            .env("MOONRUN_OVERRIDE", &runner)
            .env("MOON_NEW_EXPECTED_CWD", &workdir)
            .env("MOON_NEW_EXIT_CODE", code.to_string())
            .args([
                "-C",
                "working directory",
                "new",
                "--template",
                "./local template",
                "--quiet",
                "--user",
                "moonbitlang",
                "--name",
                "hello",
                "--",
                "-new project",
            ])
            .assert()
            .code(code)
            .stdout_eq("generator stdout\n")
            .stderr_eq("generator stderr\n");
        assert!(!workdir.join("-new project").exists());
    }
}

#[test]
fn test_moon_new_reports_a_missing_generator() {
    let dir = TestDir::new_empty();
    moon_cmd(&dir)
        .env("MOON_TOOLCHAIN_ROOT", dir.join("old-sdk"))
        .args(["new", "hello"])
        .assert()
        .failure()
        .stderr_eq(snapbox::str![[r#"
Error: Project generator missing at [..]/old-sdk/bin/moon_new.wasm. Update your MoonBit SDK to use `moon new`.

"#]]);
    assert!(!dir.join("hello").exists());
}

#[test]
fn test_moon_new_reports_a_broken_bundled_generator() {
    let dir = TestDir::new_empty();
    let toolchain = dir.join("sdk");
    let bin = toolchain.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("moon_new.wasm"), b"invalid wasm").unwrap();

    // Use the real moonrun to prove an installed but invalid artifact fails
    // before creating a project.
    moon_cmd(&dir)
        .env("MOON_TOOLCHAIN_ROOT", toolchain)
        .args(["new", "hello", "--user", "moonbitlang"])
        .assert()
        .code(1)
        .stdout_eq("")
        .stderr_eq(snapbox::str![[r#"
Error: failed to compile `[..]/sdk/bin/moon_new.wasm`

Caused by:
    Uncaught CompileError: WebAssembly.Module(): expected magic word 00 61 73 6d, found 69 6e 76 61 @+0

"#]]);
    assert!(!dir.join("hello").exists());
}

#[test]
fn test_moon_new_exist() {
    let dir = TestDir::new("moon_new/exist");
    let res = &get_stdout(
        &dir,
        ["new", "hello", "--user", "moonbitlang", "--name", "hello"],
    );

    assert!(res.contains("Created moonbitlang/hello at hello"));
    assert!(res.contains("Initialized empty Git repository"));

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(dir.join("hello"))
        .args(["new", ".", "--user", "moonbitlang", "--name", "hello"])
        .assert()
        .failure();
}

#[test]
fn test_moon_new_new() {
    let dir = TestDir::new("moon_new/new");

    let hello1 = dir.join("hello");
    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["new", "hello", "--user", "moonbitlang", "--name", "hello"])
        .assert()
        .success();
    check(
        get_stdout(&hello1, ["run", "--target", "wasm-gc", "cmd/main"]),
        expect![[r#"
            Hello
        "#]],
    );

    let hello2 = dir.join("hello2");
    std::fs::create_dir_all(&hello2).unwrap();
    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&hello2)
        .args(["new", ".", "--user", "moonbitlang", "--name", "hello"])
        .assert()
        .success();
    check(
        get_stdout(&hello2, ["run", "--target", "wasm-gc", "cmd/main"]),
        expect![[r#"
            Hello
        "#]],
    );

    let hello3 = dir.join("hello3");
    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["new", "hello3", "--user", "moonbitlang", "--name", "hello"])
        .assert()
        .success();
    check(
        get_stdout(&hello3, ["test", "--target", "wasm-gc", "-v"]),
        expect![[r#"
            Total tests: 0, passed: 0, failed: 0.
        "#]],
    );
    check(
        get_stdout(&hello3, ["test", "--target", "wasm-gc"]),
        expect![[r#"
            Total tests: 0, passed: 0, failed: 0.
        "#]],
    );

    let hello4 = dir.join("hello4");
    std::fs::create_dir_all(&hello4).unwrap();
    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&hello4)
        .args(["new", ".", "--user", "moonbitlang", "--name", "hello"])
        .assert()
        .success();
    check(
        std::fs::read_to_string(hello4.join("moon.pkg"))
            .unwrap()
            .trim(),
        expect![[""]],
    );
    check(
        get_stdout(&hello4, ["test", "--target", "wasm-gc", "-v"]),
        expect![[r#"
            Total tests: 0, passed: 0, failed: 0.
        "#]],
    );
}

#[test]
fn test_moon_new_snapshot() {
    let dir = TestDir::new("moon_new/snapshot");

    let asdf = dir.join("asdf");

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["new", "asdf"])
        .env("MOON_HOME", dir.as_ref())
        .env("MOON_TOOLCHAIN_ROOT", toolchain_root_for_tests())
        .assert()
        .success();

    // New snapshot: layout first, then file contents
    let snap = snapshot_layout_and_files(&asdf);
    expect_file!["new_snapshot.expect"].assert_eq(&snap);

    std::fs::remove_dir_all(&asdf).unwrap();

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["new", "asdf", "--user", "moonbitlang", "--name", "hello"])
        .assert()
        .success();

    let snap2 = snapshot_layout_and_files(&asdf);
    expect_file!["new_snapshot_with_user_name.expect"].assert_eq(&snap2);
    std::fs::remove_dir_all(&asdf).unwrap();

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["new", "asdf", "--user", "moonbitlang", "--name", "wow"])
        .assert()
        .success();

    let snap3 = snapshot_layout_and_files(&asdf);
    expect_file!["new_snapshot_with_user_name_different.expect"].assert_eq(&snap3);
}
