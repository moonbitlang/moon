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

#![cfg(feature = "v8")]

#[cfg(feature = "v8")]
#[path = "common/test_init.rs"]
mod test_init;

use moonrun::{Engine, RunOptions, RunOutcome, WorkingDirectory};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, Write};
#[cfg(unix)]
use std::os::fd::OwnedFd as OwnedFile;
#[cfg(windows)]
use std::os::windows::io::OwnedHandle as OwnedFile;
use std::path::Path;
use std::time::Duration;

#[test]
fn recursive_moon_processes() {
    if let Some(root) = std::env::var_os("MOONRUN_TEST_HOST_TEMP_ROOT") {
        check_host_temp_dir(Path::new(&root));
        return;
    }
    let Ok(moon) = std::env::var("MOONRUN_RECURSIVE_TEST_MOON") else {
        let moon = escargot::CargoBuild::new()
            .manifest_path(Path::new(env!("CARGO_MANIFEST_DIR")).join("../moon/Cargo.toml"))
            .bin("moon")
            .current_release()
            .run()
            .unwrap();
        snapbox::cmd::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "recursive_moon_processes", "--nocapture"])
            .env("MOONRUN_RECURSIVE_TEST_MOON", moon.path())
            .timeout(Duration::from_secs(120))
            .assert()
            .success();
        return;
    };
    let moon = Path::new(&moon);
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let moonx = root.join(format!("moonx{}", std::env::consts::EXE_SUFFIX));
    fs::hard_link(moon, &moonx).unwrap_or_else(|_| {
        fs::copy(moon, &moonx).unwrap();
    });
    let tree = Engine::default();
    // Compile against the pinned async implementation, then exercise its real
    // process APIs without changing guest imports or platform dispatch.
    let upstream =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/moonbitlang_async");
    let project = root.join("project");
    moon_test_util::test_dir::copy_tree(&upstream.join("src"), &project.join("src"), false)
        .unwrap();
    fs::copy(upstream.join("moon.mod"), project.join("moon.mod")).unwrap();
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/test_cases/test_virtual_moon.in");
    moon_test_util::test_dir::copy_tree(
        &fixture.join("parent"),
        &project.join("src/virtual_parent"),
        false,
    )
    .unwrap();
    fs::create_dir(project.join("subdir")).unwrap();
    fs::copy(fixture.join("leaf.mbtx"), project.join("subdir/leaf.mbtx")).unwrap();
    fs::write(project.join("invalid.mbtx"), "this is invalid MoonBit").unwrap();
    let untrusted_handoff = project.join("untrusted-handoff");
    fs::create_dir(&untrusted_handoff).unwrap();
    moonutil::run_handoff::RunHandoff::new(&untrusted_handoff, false).unwrap();
    // Compile the recursive guest against the pinned async sources, then serve
    // those exact bytes through a private registry cache. Recursive moonx
    // invocations need neither registry networking nor a different async version.
    snapbox::cmd::Command::new(moon)
        .current_dir(&project)
        .args(["build", "--target", "wasm", "src/virtual_parent"])
        .timeout(Duration::from_secs(90))
        .assert()
        .success();
    let moon_home = root.join("moon-home");
    let cached = moon_home.join("registry/cache/assets/test/virtual/0.0.1/main/main.wasm");
    fs::create_dir_all(cached.parent().unwrap()).unwrap();
    fs::copy(
        project.join("_build/wasm/debug/build/virtual_parent/virtual_parent.wasm"),
        cached,
    )
    .unwrap();
    // Both helper names resolve inside the guest's PATH, including recursive
    // calls. No process-global environment mutation is needed.
    let helper_moon = root.join(format!("moon{}", std::env::consts::EXE_SUFFIX));
    fs::hard_link(moon, &helper_moon).unwrap_or_else(|_| {
        fs::copy(moon, &helper_moon).unwrap();
    });
    let path = std::env::join_paths(
        std::iter::once(root.to_owned()).chain(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        )),
    )
    .unwrap();
    // Only this subprocess has an unusable system temporary directory.
    let unavailable = root.join("missing");
    snapbox::cmd::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "recursive_moon_processes", "--nocapture"])
        .env("MOONRUN_TEST_HOST_TEMP_ROOT", root)
        .env("TMPDIR", &unavailable)
        .env("TMP", &unavailable)
        .env("TEMP", &unavailable)
        .env("PATH", &path)
        .env("MOON_HOME", &moon_home)
        .env("MOON_TOOLCHAIN_ROOT", moonutil::toolchain::toolchain_root())
        .env("MOONRUN_OVERRIDE", snapbox::cmd::cargo_bin!("moonrun"))
        .timeout(Duration::from_secs(30))
        .assert()
        .success();
    // The child may launch its moonx grandchild but no arbitrary program.
    fs::write(
        project.join("child-policy.toml"),
        r#"
[env]
from_host = ["*"]
[[process.allow]]
program = "moonx"
"#,
    )
    .unwrap();
    let policy = root.join("parent-policy.json");
    fs::write(
        &policy,
        serde_json::to_vec(&serde_json::json!({
            "process": { "virtualize": true, "allow": [{"program":"moonx"}] }, "env": { "from_host": ["*"], "set": {
                "PATH": path.to_str().unwrap(),
                "MOON_HOME": moon_home.to_str().unwrap(),
                "MOON_TOOLCHAIN_ROOT": moonutil::toolchain::toolchain_root().to_str().unwrap(),
            } }
        }))
        .unwrap(),
    )
    .unwrap();
    let stdout = tempfile::tempfile().unwrap();
    let stderr = tempfile::tempfile().unwrap();
    let parent = tree
        .spawn_moon(
            None,
            moon,
            &["run".into(), "src/virtual_parent".into()],
            RunOptions::default()
                .with_virtualize(true)
                .with_policy_file(&policy)
                .unwrap()
                .with_working_directory(WorkingDirectory::Fixed(project.clone()))
                .with_stdio(
                    tempfile::tempfile().unwrap(),
                    stdout.try_clone().unwrap(),
                    stderr.try_clone().unwrap(),
                ),
        )
        .unwrap();
    let outcome = tree.wait(parent);
    let diagnostics = contents(stderr);
    assert_eq!(outcome.unwrap(), RunOutcome::Completed, "{diagnostics}");
    let output = contents(stdout);
    let lines: Vec<_> = output.lines().collect();
    assert_eq!(lines.len(), 5, "{output}\n{diagnostics}");
    assert_eq!(lines[0], parent.to_string());
    let ids = lines[..3]
        .iter()
        .map(|line| line.parse::<i32>().unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(ids.len(), 3);
    assert!(ids.iter().all(|pid| *pid >= 1 << 30));
    assert_eq!(&lines[3..], ["grandchild", "arg with spaces"]);
    assert!(tree.snapshot().is_empty(), "descendants were not reaped");
    assert!(!untrusted_handoff.join("result.json").exists());

    snapbox::cmd::Command::new(moon)
        .current_dir(&project)
        .args(["run", "--target=wasm", "--wasm-policy"])
        .arg(&policy)
        .arg("src/virtual_parent")
        .env("MOONRUN_OVERRIDE", snapbox::cmd::cargo_bin!("moonrun"))
        .timeout(Duration::from_secs(90))
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
[..]
[..]
[..]
grandchild
arg with spaces

"#]]);

    snapbox::cmd::Command::new(snapbox::cmd::cargo_bin!("moonrun"))
        .current_dir(&project)
        .arg("--policy")
        .arg(&policy)
        .arg(project.join("_build/wasm/debug/build/virtual_parent/virtual_parent.wasm"))
        .timeout(Duration::from_secs(90))
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
[..]
[..]
[..]
grandchild
arg with spaces

"#]]);
    let denied_policy = root.join("denied.json");
    fs::write(&denied_policy, br#"{"process":{"virtualize":true}}"#).unwrap();
    snapbox::cmd::Command::new(snapbox::cmd::cargo_bin!("moonrun"))
        .current_dir(&project)
        .args(["--policy"])
        .arg(&denied_policy)
        .arg(project.join("_build/wasm/debug/build/virtual_parent/virtual_parent.wasm"))
        .arg("denied")
        .timeout(Duration::from_secs(10))
        .assert()
        .success()
        .stdout_eq("spawn denied\n");

    snapbox::cmd::Command::new(snapbox::cmd::cargo_bin!("moonrun"))
        .current_dir(&project)
        .args(["--policy"])
        .arg(&policy)
        .arg(project.join("_build/wasm/debug/build/virtual_parent/virtual_parent.wasm"))
        .arg("orphan")
        .timeout(Duration::from_secs(30))
        .assert()
        .success()
        .stdout_eq("root spawning\nadopted child completed\n");

    #[cfg(unix)]
    {
        use std::os::unix::process::{CommandExt, ExitStatusExt};
        use std::process::{Child, Command, Stdio};
        use std::sync::mpsc;
        use std::time::Instant;

        struct ChildGuard(Option<Child>);

        impl Drop for ChildGuard {
            fn drop(&mut self) {
                if let Some(mut child) = self.0.take() {
                    // This test alone creates the group. Failure before the
                    // ready handshake must also stop a still-running build
                    // helper; never signal the test runner's process group.
                    unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        }

        let temporary = tempfile::tempdir().unwrap();
        let stderr = tempfile::tempfile().unwrap();
        let mut child = ChildGuard(Some(
            Command::new(snapbox::cmd::cargo_bin!("moonrun"))
                .current_dir(&project)
                .args(["--policy"])
                .arg(&policy)
                .arg(project.join("_build/wasm/debug/build/virtual_parent/virtual_parent.wasm"))
                .arg("orphan-loop")
                .env("TMPDIR", temporary.path())
                .env("TMP", temporary.path())
                .env("TEMP", temporary.path())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(stderr.try_clone().unwrap())
                .process_group(0)
                .spawn()
                .unwrap(),
        ));
        let stdout = child.0.as_mut().unwrap().stdout.take().unwrap();
        let (send, receive) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            let lines = BufReader::new(stdout)
                .lines()
                .take(2)
                .collect::<std::io::Result<Vec<_>>>();
            let _ = send.send(lines);
        });
        let lines = match receive.recv_timeout(Duration::from_secs(30)) {
            Ok(lines) => {
                reader.join().unwrap();
                lines.unwrap()
            }
            Err(error) => {
                drop(child);
                reader.join().unwrap();
                panic!("adopted child did not start: {error}\n{}", contents(stderr));
            }
        };
        assert_eq!(lines, ["root spawning", "ready"]);
        // The second line comes from the delivered Wasm, after Moon has exited.
        // Its handoff directory must remain owned until session shutdown reaps
        // that execution. This does not exercise build-helper cancellation.
        let handoffs = fs::read_dir(temporary.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.join("result.json").is_file())
            .collect::<Vec<_>>();
        assert_eq!(handoffs.len(), 1, "expected one live artifact handoff");
        let pid = child.0.as_ref().unwrap().id() as libc::pid_t;
        assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            if let Some(status) = child.0.as_mut().unwrap().try_wait().unwrap() {
                // try_wait has reaped this PID. Disarm the guard before any
                // assertion, so failure cannot signal a subsequently reused ID.
                drop(child.0.take());
                break status;
            }
            assert!(Instant::now() < deadline, "CLI shutdown did not finish");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(status.signal(), Some(libc::SIGTERM), "{}", contents(stderr));
        assert!(
            fs::read_dir(temporary.path()).unwrap().next().is_none(),
            "CLI exited before cleaning its adopted child's handoff: {handoffs:?}",
        );
    }
}

fn check_host_temp_dir(root: &Path) {
    let host = tempfile::tempdir_in(root).unwrap();
    let guest = tempfile::tempdir_in(root).unwrap();
    let wasm = root.join("project/_build/wasm/debug/build/virtual_parent/virtual_parent.wasm");
    let tree = Engine::default();
    let module = tree.load_file(wasm).unwrap();
    let policy = root.join("temp-policy.json");
    fs::write(
        &policy,
        serde_json::to_vec(&serde_json::json!({
            "env": { "from_host": ["*"], "set": {
                "TMPDIR": root, "TMP": root, "TEMP": root
            }},
            "process": { "allow": [{"program":"moonx", "args_prefix":["test/virtual/main@0.0.1"]}] }
        }))
        .unwrap(),
    )
    .unwrap();
    let options = || {
        RunOptions::default()
            .with_policy_file(&policy)
            .unwrap()
            .with_host_temp_dir(host.path())
    };
    // The native moonx can run the cached guest, whose attempt to run
    // moonx --version is denied by the policy it received from its parent.
    let stderr = tempfile::tempfile_in(root).unwrap();
    let output = tempfile::tempfile_in(root).unwrap();
    assert_eq!(
        tree.run(
            &module,
            options().with_args(["native-policy"]).with_stdio(
                tempfile::tempfile_in(root).unwrap(),
                output.try_clone().unwrap(),
                stderr.try_clone().unwrap()
            )
        )
        .unwrap(),
        RunOutcome::Completed,
        "{}",
        contents(stderr.try_clone().unwrap())
    );
    assert_eq!(contents(output), "spawn denied\n");

    // Reap the parent before letting the adopted child start its grandchild.
    let (input, mut release) = std::io::pipe().unwrap();
    let (ready, output) = std::io::pipe().unwrap();
    let parent = tree
        .spawn(
            None,
            &module,
            options()
                .with_virtualize(true)
                .with_args(["host-temp-parent", guest.path().to_str().unwrap()])
                .with_stdio(
                    File::from(OwnedFile::from(input)),
                    File::from(OwnedFile::from(output)),
                    stderr.try_clone().unwrap(),
                ),
        )
        .unwrap();
    assert_eq!(tree.wait(parent).unwrap(), RunOutcome::Completed);
    let children = tree.snapshot();
    let [child] = children.as_slice() else {
        panic!("expected one adopted child: {children:?}")
    };
    assert_eq!(child.parent, None);
    release.write_all(b"go").unwrap();
    let mut marker = String::new();
    BufReader::new(ready).read_line(&mut marker).unwrap();
    assert_eq!(
        marker,
        "ready\n",
        "{}",
        contents(stderr.try_clone().unwrap())
    );
    // Both artifacts are still live while the grandchild waits for its input.
    let handoffs = fs::read_dir(host.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.join("result.json").is_file())
        .collect::<Vec<_>>();
    assert_eq!(handoffs.len(), 2);
    #[cfg(unix)]
    for path in handoffs {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    }
    release.write_all(b"go").unwrap();
    assert_eq!(tree.wait(child.pid).unwrap(), RunOutcome::Completed);
}

fn contents(mut file: File) -> String {
    file.rewind().unwrap();
    let mut output = String::new();
    file.read_to_string(&mut output).unwrap();
    output
}
