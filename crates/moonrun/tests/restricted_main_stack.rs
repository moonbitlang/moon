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

#[cfg(all(target_os = "linux", target_env = "gnu", feature = "v8"))]
fn main() -> anyhow::Result<()> {
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    // Load the module before denying file reads. The only file needed for the
    // old spawn-time stack query on glibc's main thread was /proc/self/maps.
    let engine = moonrun::Engine::default();
    let module = engine.compile(
        "empty.wasm",
        wat::parse_str(r#"(module (func (export "_start")))"#)?,
    )?;

    // Set a finite soft limit without changing the hard limit.
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    if unsafe { libc::getrlimit(libc::RLIMIT_STACK, &mut limit) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    limit.rlim_cur = limit.rlim_max.min(8 * 1024 * 1024);
    if unsafe { libc::setrlimit(libc::RLIMIT_STACK, &limit) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    std::fs::File::open("/proc/self/maps")?;

    // Landlock ABI 1 takes a single u64 (handled_access_fs). With no allow
    // rules, the new domain denies READ_FILE to this thread and its children.
    let read_file: u64 = 1 << 2;
    let fd = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            &read_file,
            size_of_val(&read_file),
            0u32,
        )
    };
    if fd < 0 {
        let error = io::Error::last_os_error();
        if matches!(error.raw_os_error(), Some(libc::ENOSYS | libc::EOPNOTSUPP)) {
            eprintln!("Skipping: Landlock unavailable ({error})");
            return Ok(());
        }
        return Err(error.into());
    }
    let rules = unsafe { OwnedFd::from_raw_fd(fd as _) };
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0
        || unsafe { libc::syscall(libc::SYS_landlock_restrict_self, rules.as_raw_fd(), 0u32) } != 0
    {
        return Err(io::Error::last_os_error().into());
    }
    assert_eq!(
        std::fs::File::open("/proc/self/maps")
            .unwrap_err()
            .raw_os_error(),
        Some(libc::EACCES)
    );

    let pid = engine.spawn(None, &module, moonrun::RunOptions::default())?;
    assert_eq!(engine.wait(pid)?, moonrun::RunOutcome::Completed);
    if limit.rlim_max == libc::RLIM_INFINITY {
        limit.rlim_cur = libc::RLIM_INFINITY;
        if unsafe { libc::setrlimit(libc::RLIMIT_STACK, &limit) } != 0 {
            return Err(io::Error::last_os_error().into());
        }
        let err = engine
            .spawn(None, &module, moonrun::RunOptions::default())
            .unwrap_err();
        assert!(format!("{:#}", anyhow::Error::new(err)).contains("RLIMIT_STACK is unlimited"));
    }
    Ok(())
}

#[cfg(not(all(target_os = "linux", target_env = "gnu", feature = "v8")))]
fn main() {}
