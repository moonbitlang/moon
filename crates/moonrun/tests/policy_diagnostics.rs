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

//! Policy reports belong to the embedding Engine, not guest standard streams.

#[cfg(feature = "v8")]
#[path = "common/test_init.rs"]
mod test_init;

use moonrun::{Engine, RunOptions, RunOutcome, WorkingDirectory};

fn denied_operations() -> Vec<u8> {
    #[cfg(unix)]
    let denied = libc::EACCES;
    #[cfg(windows)]
    let denied = windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
    wat::parse_str(format!(r#"(module
        (import "moonbitlang/async" "thread_pool/make_open_job" (func $open (param i32 i32 i32 i32 i32 i32 i32) (result i64)))
        (import "moonbitlang/async" "thread_pool/make_getaddrinfo_job" (func $dns (param i32 i32) (result i64)))
        (import "moonbitlang/async" "thread_pool/run_job" (func $run (param i64)))
        (import "moonbitlang/async" "thread_pool/job_get_err" (func $err (param i64) (result i32)))
        (import "moonbitlang/async" "thread_pool/free_job" (func $free (param i64)))
        (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32) (result i32)))
        (memory (export "memory") 1)
        (data (i32.const 0) "f\00i\00l\00e\00")
        (data (i32.const 16) "E\00x\00a\00m\00p\00l\00e\00.\00C\00O\00M\00.\00")
        (data (i32.const 64) "guest\n")
        (func $denied (param $job i64)
            local.get $job call $run
            local.get $job call $err i32.const {denied} i32.ne if unreachable end
            local.get $job call $free)
        (func (export "_start")
            i32.const 0 i32.const 4 i32.const 0 i32.const 0 i32.const 0 i32.const 0 i32.const 0 call $open call $denied
            i32.const 16 i32.const 12 call $dns call $denied
            i32.const 80 i32.const 64 i32.store
            i32.const 84 i32.const 6 i32.store
            i32.const 2 i32.const 80 i32.const 1 i32.const 88 call $write if unreachable end))"#)).unwrap()
}

const REPORTS: &str = "Sandbox policy blocked file read: \"file\"\nSandbox policy blocked DNS lookup: \"Example.COM.\"\n";

#[test]
fn engines_route_reports_independently_of_guest_stdio() {
    let directory = tempfile::tempdir().unwrap();
    let policy = directory.path().join("policy.toml");
    std::fs::write(&policy, "").unwrap();
    let first_log = directory.path().join("first.log");
    let second_log = directory.path().join("second.log");
    let first =
        Engine::default().with_policy_diagnostics(std::fs::File::create(&first_log).unwrap());
    let second =
        Engine::default().with_policy_diagnostics(std::fs::File::create(&second_log).unwrap());
    for (engine, first_count, second_count) in
        [(first.clone(), 1, 0), (second, 1, 1), (first, 2, 1)]
    {
        let guest_log = directory.path().join("guest.log");
        let module = engine.compile("denied.wasm", denied_operations()).unwrap();
        let options = RunOptions::default()
            .with_policy_file(&policy)
            .unwrap()
            .with_working_directory(WorkingDirectory::Fixed(directory.path().to_owned()))
            .with_stdio(
                tempfile::tempfile().unwrap(),
                tempfile::tempfile().unwrap(),
                std::fs::File::create(&guest_log).unwrap(),
            );
        assert_eq!(engine.run(&module, options).unwrap(), RunOutcome::Completed);
        assert_eq!(std::fs::read_to_string(&guest_log).unwrap(), "guest\n");
        assert_eq!(
            std::fs::read_to_string(&first_log).unwrap(),
            REPORTS.repeat(first_count)
        );
        assert_eq!(
            std::fs::read_to_string(&second_log).unwrap(),
            REPORTS.repeat(second_count)
        );
    }
}

#[test]
fn failing_report_writer_preserves_guest_permission_errors() {
    let directory = tempfile::tempdir().unwrap();
    let policy = directory.path().join("policy.toml");
    std::fs::write(&policy, "").unwrap();
    // A read-only File reliably rejects writes without relying on pipe timing.
    let engine = Engine::default().with_policy_diagnostics(std::fs::File::open(&policy).unwrap());
    let module = engine.compile("denied.wasm", denied_operations()).unwrap();
    let options = RunOptions::default()
        .with_policy_file(&policy)
        .unwrap()
        .with_stdio(
            tempfile::tempfile().unwrap(),
            tempfile::tempfile().unwrap(),
            tempfile::tempfile().unwrap(),
        );
    assert_eq!(engine.run(&module, options).unwrap(), RunOutcome::Completed);
    assert_eq!(std::fs::read(&policy).unwrap(), b"");
}

#[test]
fn cli_keeps_policy_reports_on_host_stderr() {
    let directory = tempfile::tempdir().unwrap();
    let policy = directory.path().join("policy.toml");
    let program = directory.path().join("denied.wasm");
    std::fs::write(&policy, "").unwrap();
    std::fs::write(&program, denied_operations()).unwrap();
    snapbox::cmd::Command::new(snapbox::cmd::cargo_bin!("moonrun"))
        .current_dir(directory.path())
        .arg("--policy")
        .arg(&policy)
        .arg(&program)
        .assert()
        .success()
        .stdout_eq("")
        .stderr_eq(format!("{REPORTS}guest\n"));
}
