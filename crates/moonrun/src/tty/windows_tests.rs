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

use super::*;
use std::io::{Read, Seek};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use windows_sys::Win32::Foundation::{ERROR_INVALID_ADDRESS, ERROR_OPERATION_ABORTED};
use windows_sys::Win32::System::Console::*;
use windows_sys::Win32::System::Threading::SetEvent;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_MENU;

#[test]
fn windows_tty_lifecycle() {
    // Console attachment is process-global. Keep it out of the test runner:
    // rerun this test in a private hidden console.
    const CHILD: &str = "MOONRUN_TEST_TTY_CHILD";
    if std::env::var_os(CHILD).is_none() {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{
            HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0,
        };
        use windows_sys::Win32::System::Threading::*;

        // CREATE_NEW_CONSOLE plus SW_HIDE prevents default-terminal delegation and
        // user input from interfering. std::process::Command cannot set wShowWindow.
        let mut output = tempfile::tempfile().unwrap();
        let output_handle = output.as_raw_handle();
        assert_ne!(
            unsafe {
                SetHandleInformation(output_handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT)
            },
            0
        );
        let mut command: Vec<u16> = format!(
            "\"{}\" --exact tty::windows_tests::windows_tty_lifecycle --nocapture",
            std::env::current_exe().unwrap().display()
        )
        .encode_utf16()
        .chain([0])
        .collect();
        // `CreateProcessW` takes no environment additions, and setting `CHILD`
        // here would race with other tests, so pass a complete block. Windows
        // expects it sorted by name, case-insensitively.
        let mut environment: Vec<(OsString, OsString)> = std::env::vars_os()
            .filter(|(name, _)| !name.eq_ignore_ascii_case(CHILD))
            .chain([(CHILD.into(), "1".into())])
            .collect();
        environment.sort_by_cached_key(|(name, _)| name.to_string_lossy().to_uppercase());
        let mut environment_block: Vec<u16> = Vec::new();
        for (name, value) in &environment {
            environment_block.extend(name.encode_wide());
            environment_block.push(u16::from(b'='));
            environment_block.extend(value.encode_wide());
            environment_block.push(0);
        }
        environment_block.push(0);
        let startup = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            dwFlags: STARTF_USESHOWWINDOW | STARTF_USESTDHANDLES,
            wShowWindow: 0, // SW_HIDE
            hStdInput: output_handle,
            hStdOutput: output_handle,
            hStdError: output_handle,
            ..unsafe { std::mem::zeroed() }
        };
        let mut process = unsafe { std::mem::zeroed::<PROCESS_INFORMATION>() };
        assert_ne!(
            unsafe {
                CreateProcessW(
                    std::ptr::null(),
                    command.as_mut_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    1,
                    CREATE_NEW_CONSOLE | CREATE_UNICODE_ENVIRONMENT,
                    environment_block.as_ptr().cast(),
                    std::ptr::null(),
                    &startup,
                    &mut process,
                )
            },
            0
        );
        let process_handle = unsafe { OwnedHandle::from_raw_handle(process.hProcess) };
        let _thread = unsafe { OwnedHandle::from_raw_handle(process.hThread) };
        let wait = unsafe { WaitForSingleObject(process_handle.as_raw_handle(), 30_000) };
        if wait != WAIT_OBJECT_0 {
            unsafe { TerminateProcess(process_handle.as_raw_handle(), 1) };
            panic!("TTY subprocess did not finish within 30 seconds");
        }
        let mut code = 0;
        assert_ne!(
            unsafe { GetExitCodeProcess(process_handle.as_raw_handle(), &mut code) },
            0
        );
        output.rewind().unwrap();
        let mut log = String::new();
        output.read_to_string(&mut log).unwrap();
        assert_eq!(code, 0, "{log}");
        return;
    }
    let host = HostTty::new(true);
    let tty = host.open().expect("open the Windows controlling terminal");
    let packed_size = host.size(&tty.output).unwrap();
    assert!(packed_size >> 32 > 0);
    assert!(packed_size & 0xffff_ffff > 0);
    let mut info = unsafe { std::mem::zeroed::<CONSOLE_SCREEN_BUFFER_INFO>() };
    assert_ne!(
        unsafe { GetConsoleScreenBufferInfo(raw(&tty.output), &mut info) },
        0
    );
    assert_eq!(
        packed_size >> 32,
        i64::from(info.srWindow.Bottom - info.srWindow.Top + 1)
    );
    assert_eq!(
        packed_size & 0xffff_ffff,
        i64::from(info.srWindow.Right - info.srWindow.Left + 1)
    );
    state_roundtrip(&host, &tty);
    guest_owns_state(&tty);
    console_input_records(&host, tty);
    console_read_cancellation(&host);
    console_read_cancellation_after_drain(&host);
    // No controlling console must remain an error, rather than falling back to stdio.
    assert_ne!(unsafe { FreeConsole() }, 0);
    assert!(host.open().is_err());
}

fn raw(resource: &Resource) -> std::os::windows::io::RawHandle {
    resource.as_handle().unwrap().as_raw_handle()
}

fn mode(resource: &Resource) -> u32 {
    let mut mode = 0;
    assert_ne!(unsafe { GetConsoleMode(raw(resource), &mut mode) }, 0);
    mode
}

/// The raw state `@tty.State::make_raw` computes from `state` in the guest.
fn make_raw(state: &[u8]) -> Vec<u8> {
    let input = u32::from_le_bytes(state[..4].try_into().unwrap());
    let output = u32::from_le_bytes(state[4..].try_into().unwrap());
    let input = (input
        & !(ENABLE_ECHO_INPUT
            | ENABLE_LINE_INPUT
            | ENABLE_PROCESSED_INPUT
            | ENABLE_QUICK_EDIT_MODE))
        | ENABLE_VIRTUAL_TERMINAL_INPUT
        | ENABLE_WINDOW_INPUT
        | ENABLE_EXTENDED_FLAGS;
    let output = output
        | ENABLE_PROCESSED_OUTPUT
        | ENABLE_VIRTUAL_TERMINAL_PROCESSING
        | DISABLE_NEWLINE_AUTO_RETURN;
    [input.to_le_bytes(), output.to_le_bytes()].concat()
}

fn state_roundtrip(host: &HostTty, tty: &TtyResources) {
    let saved = (mode(&tty.input), mode(&tty.output));
    let state = host.get_state(&tty.input, &tty.output).unwrap();
    assert_eq!(state.len(), state_size());
    assert_eq!(&state[..4], saved.0.to_le_bytes());
    assert_eq!(&state[4..], saved.1.to_le_bytes());
    let raw = make_raw(&state);
    host.set_state(&tty.input, &tty.output, &raw).unwrap();
    assert_eq!(host.get_state(&tty.input, &tty.output).unwrap(), raw);
    let raw_modes = (mode(&tty.input), mode(&tty.output));
    for len in [0, state_size() - 1, state_size() + 1] {
        assert_eq!(
            host.set_state(&tty.input, &tty.output, &vec![0; len]),
            Err(crate::async_host::AsyncHostError::Inval)
        );
        assert_eq!((mode(&tty.input), mode(&tty.output)), raw_modes);
    }
    host.set_state(&tty.input, &tty.output, &state).unwrap();
    assert_eq!((mode(&tty.input), mode(&tty.output)), saved);
    // State is reusable bytes, not a consumed host Handle.
    host.set_state(&tty.input, &tty.output, &state).unwrap();
    assert_eq!((mode(&tty.input), mode(&tty.output)), saved);
}

fn guest_owns_state(tty: &TtyResources) {
    let saved = (mode(&tty.input), mode(&tty.output));
    let raw_state = make_raw(&[saved.0.to_le_bytes(), saved.1.to_le_bytes()].concat());
    let raw_input = u32::from_le_bytes(raw_state[..4].try_into().unwrap());
    let raw_output = u32::from_le_bytes(raw_state[4..].try_into().unwrap());
    let engine = crate::Engine::default();
    for trap in [false, true] {
        let finish = if trap {
            "unreachable"
        } else {
            "(call $check (call $set (i64.load (i32.const 0)) (i64.load (i32.const 8)) (i32.const 41)))"
        };
        let source = format!(
            r#"(module
            (import "moonbitlang/async" "tty/open" (func $open (param i32 i32) (result i32)))
            (import "moonbitlang/async" "tty/get_state" (func $get (param i64 i64 i32) (result i32)))
            (import "moonbitlang/async" "tty/set_state" (func $set (param i64 i64 i32) (result i32)))
            (import "moonbitlang/async" "tty/size" (func $size (param i64) (result i64)))
            (import "moonbitlang/async" "fd_util/close_fd" (func $close (param i64) (result i32)))
            (memory (export "memory") 1)
            (func $check (param $err i32) (if (local.get $err) (then unreachable)))
            (func (export "_start")
                ;; Too short a destination returns ERROR_INVALID_ADDRESS without opening anything.
                (call $check (i32.ne (call $open (i32.const 0) (i32.const 1)) (i32.const {invalid_addr})))
                (call $check (call $open (i32.const 0) (i32.const 2)))
                (call $check (i64.eq (i64.load (i32.const 0)) (i64.load (i32.const 8))))
                (call $check (i64.le_s (call $size (i64.load (i32.const 8))) (i64.const 0)))
                ;; An invalid destination fails.
                (call $check (i32.ne (call $get (i64.load (i32.const 0)) (i64.load (i32.const 8)) (i32.const 65532)) (i32.const -1)))
                (call $check (call $get (i64.load (i32.const 0)) (i64.load (i32.const 8)) (i32.const 32)))
                (call $check (i32.ne (i32.load (i32.const 32)) (i32.const {input_mode})))
                (call $check (i32.ne (i32.load (i32.const 36)) (i32.const {output_mode})))
                ;; The guest computes the raw state itself.
                (i32.store (i32.const 48) (i32.const {raw_input}))
                (i32.store (i32.const 52) (i32.const {raw_output}))
                (call $check (call $set (i64.load (i32.const 0)) (i64.load (i32.const 8)) (i32.const 48)))
                ;; Move the saved bytes to an unaligned buffer and erase the original.
                (memory.copy (i32.const 41) (i32.const 32) (i32.const 8))
                (memory.fill (i32.const 32) (i32.const 0) (i32.const 8))
                (call $check (i32.ne (call $set (i64.load (i32.const 0)) (i64.load (i32.const 8)) (i32.const 65532)) (i32.const -1)))
                {finish}
                (call $check (call $close (i64.load (i32.const 0))))
                (call $check (call $close (i64.load (i32.const 8))))))"#,
            invalid_addr = ERROR_INVALID_ADDRESS as i32,
            input_mode = saved.0 as i32,
            output_mode = saved.1 as i32,
            raw_input = raw_input as i32,
            raw_output = raw_output as i32,
        );
        let module = engine
            .compile("tty-modes.wasm", wat::parse_str(source).unwrap())
            .unwrap();
        let outcome = engine.run(&module, crate::RunOptions::default()).unwrap();
        assert_eq!(
            outcome,
            if trap {
                crate::RunOutcome::Exited(1)
            } else {
                crate::RunOutcome::Completed
            }
        );
        if trap {
            // Like upstream, dropping the Runtime closes Resources but does not
            // restore a configuration whose only saved copy belonged to the guest.
            assert_ne!((mode(&tty.input), mode(&tty.output)), saved);
            assert_ne!(unsafe { SetConsoleMode(raw(&tty.input), saved.0) }, 0);
            assert_ne!(unsafe { SetConsoleMode(raw(&tty.output), saved.1) }, 0);
        } else {
            assert_eq!((mode(&tty.input), mode(&tty.output)), saved);
        }
    }
}

fn key(unit: u16, down: bool, virtual_key: u16, scan_code: u16) -> INPUT_RECORD {
    INPUT_RECORD {
        EventType: KEY_EVENT as u16,
        Event: INPUT_RECORD_0 {
            KeyEvent: KEY_EVENT_RECORD {
                bKeyDown: i32::from(down),
                wRepeatCount: 1,
                wVirtualKeyCode: virtual_key,
                wVirtualScanCode: scan_code,
                uChar: KEY_EVENT_RECORD_0 { UnicodeChar: unit },
                dwControlKeyState: 0,
            },
        },
    }
}

fn inject(input: &Resource, records: &[INPUT_RECORD]) {
    let mut count = 0;
    assert_ne!(
        unsafe {
            WriteConsoleInputW(
                raw(input),
                records.as_ptr(),
                records.len() as u32,
                &mut count,
            )
        },
        0
    );
    assert_eq!(count as usize, records.len());
}

fn console_input_records(host: &HostTty, tty: TtyResources) {
    use crate::filesystem::{HostFs, Job};
    let fs = HostFs::default();
    let state = host.get_state(&tty.input, &tty.output).unwrap();
    host.set_state(&tty.input, &tty.output, &make_raw(&state))
        .unwrap();
    let input = Arc::new(tty.input);
    assert_ne!(unsafe { FlushConsoleInputBuffer(raw(&input)) }, 0);
    let resize = INPUT_RECORD {
        EventType: WINDOW_BUFFER_SIZE_EVENT as u16,
        Event: INPUT_RECORD_0 {
            WindowBufferSizeEvent: WINDOW_BUFFER_SIZE_RECORD {
                dwSize: COORD { X: 80, Y: 25 },
            },
        },
    };
    let records = [
        key(0x03bb, true, 0, 1),
        key(b'x' as u16, false, 0, 1),
        key(0, true, 0, 1),
        // NUL from Ctrl+Space, synthesized by conhost with scan code 0
        key(0, true, 0, 0),
        key(0xd83d, false, VK_MENU, 1),
        key(0xde00, false, VK_MENU, 1),
        INPUT_RECORD {
            EventType: FOCUS_EVENT as u16,
            Event: INPUT_RECORD_0 {
                FocusEvent: FOCUS_EVENT_RECORD { bSetFocus: 1 },
            },
        },
        INPUT_RECORD {
            EventType: FOCUS_EVENT as u16,
            Event: INPUT_RECORD_0 {
                FocusEvent: FOCUS_EVENT_RECORD { bSetFocus: 0 },
            },
        },
        resize,
    ];
    inject(&input, &records);
    // A cancelled Job leaves nothing behind for the next one.
    let cancelled = Job::read_console_input(input.clone(), 80).unwrap();
    let cancel = cancelled.cancellation_resource().unwrap();
    assert_ne!(unsafe { SetEvent(raw(&cancel)) }, 0);
    drop(cancelled);
    // Read every record, so the resize at the end is seen with the input.
    let mut job = Job::read_console_input(input.clone(), records.len() as u32 * 10).unwrap();
    assert_eq!(job.run(&fs).unwrap(), 4);
    assert!(job.read_console_input_resized().unwrap());
    let mut memory = [0_u8; 8];
    job.copy_read_console_result(0, &mut memory, 0, 0, 4)
        .unwrap();
    let text: Vec<u16> = memory
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    // Focus events are dropped, as in native.
    assert_eq!(text, [0x03bb, 0, 0xd83d, 0xde00]);
    inject(&input, &[resize]);
    let mut empty = Job::read_console_input(input.clone(), 9).unwrap();
    assert_eq!(
        empty.run(&fs),
        Err(crate::async_host::AsyncHostError::Inval)
    );
    let mut job = Job::read_console_input(input.clone(), 10).unwrap();
    assert_eq!(job.run(&fs).unwrap(), -1);
    assert!(job.read_console_input_resized().unwrap());
    host.set_state(&input, &tty.output, &state).unwrap();
}

fn console_read_cancellation(host: &HostTty) {
    use crate::filesystem::HostFs;
    use crate::thread_pool::*;
    use slotmap::Key;
    for before_read in [true, false] {
        let tty = host.open().unwrap();
        assert_ne!(unsafe { FlushConsoleInputBuffer(raw(&tty.input)) }, 0);
        let input = Arc::new(tty.input);
        let job = crate::filesystem::Job::read_console_input(input, 30).unwrap();
        let (started, ready) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let (completed, results) = mpsc::channel();
        let fs = Arc::new(HostFs::default());
        let worker = Worker::spawn(
            WorkerJob::new(
                WorkerCompletionId::from_abi(1),
                crate::async_host::HandleKey::null(),
                job.into(),
            ),
            move |job| {
                started.send(()).unwrap();
                resume.recv().unwrap();
                run_host_job(&mut job.job, &fs);
            },
            completed,
            WorkerCompletionDestination::Test(Box::new(|_| {})),
        );
        ready.recv_timeout(Duration::from_secs(3)).unwrap();
        if before_read {
            assert_eq!(worker.cancel().unwrap(), CancellationOutcome::NeedWait);
            release.send(()).unwrap();
        } else {
            release.send(()).unwrap();
            // Let the empty-console wait start; shutdown must wake and join it.
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(shutdown_workers([worker]).is_empty());
        let result = results.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(result.job.err(), ERROR_OPERATION_ABORTED as i32);
    }
}

/// Another reader of the same console can drain the input between the wakeup
/// and the read. The Job must stay cancellable instead of blocking until more
/// input arrives.
fn console_read_cancellation_after_drain(host: &HostTty) {
    use crate::filesystem::HostFs;
    use crate::thread_pool::*;
    use slotmap::Key;
    const ATTEMPTS: usize = 50;
    let tty = host.open().unwrap();
    let input = Arc::new(tty.input);
    let mut drained = 0;
    for _ in 0..ATTEMPTS {
        assert_ne!(unsafe { FlushConsoleInputBuffer(raw(&input)) }, 0);
        // Like the worker, the competitor waits for the console to be signaled
        // before reading, so both race for the same record.
        let (competitor_done, competitor_result) = mpsc::channel();
        let competitor_input = raw(&input) as usize;
        let competitor = std::thread::spawn(move || {
            use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};
            let mut record = unsafe { std::mem::zeroed::<INPUT_RECORD>() };
            let mut count = 0;
            unsafe { WaitForSingleObject(competitor_input as _, INFINITE) };
            let ok =
                unsafe { ReadConsoleInputW(competitor_input as _, &mut record, 1, &mut count) };
            competitor_done.send((ok, count)).unwrap();
        });
        std::thread::sleep(Duration::from_millis(10));
        let job = crate::filesystem::Job::read_console_input(input.clone(), 30).unwrap();
        let (completed, results) = mpsc::channel();
        let fs = Arc::new(HostFs::default());
        let worker = Worker::spawn(
            WorkerJob::new(
                WorkerCompletionId::from_abi(1),
                crate::async_host::HandleKey::null(),
                job.into(),
            ),
            move |job| run_host_job(&mut job.job, &fs),
            completed,
            WorkerCompletionDestination::Test(Box::new(|_| {})),
        );
        // Race only once the worker runs the Job. Before that, cancellation
        // targets the thread and returns RetryLater, which MoonBit retries.
        while !matches!(
            worker.cancellation_target(),
            WorkerCancellationTarget::Resource(_)
        ) {
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(10));
        inject(&input, &[key(u16::from(b'a'), true, 0, 1)]);
        match competitor_result.recv_timeout(Duration::from_millis(200)) {
            Ok((ok, count)) => {
                assert_ne!(ok, 0);
                assert_eq!(count, 1);
                drained += 1;
                assert_eq!(worker.cancel().unwrap(), CancellationOutcome::NeedWait);
                let result = results.recv_timeout(Duration::from_secs(3));
                if result.is_err() {
                    // Release the blocked worker before failing.
                    inject(&input, &[key(u16::from(b'b'), true, 0, 1)]);
                }
                let result = result.expect("a drained console read must stay cancellable");
                assert_eq!(result.job.err(), ERROR_OPERATION_ABORTED as i32);
            }
            Err(_) => {
                // The worker won the record; release the competitor.
                results.recv_timeout(Duration::from_secs(3)).unwrap();
                inject(&input, &[key(u16::from(b'c'), true, 0, 1)]);
                competitor_result
                    .recv_timeout(Duration::from_secs(3))
                    .unwrap();
            }
        }
        assert!(shutdown_workers([worker]).is_empty());
        competitor.join().unwrap();
    }
    assert!(
        drained > 0,
        "the competitor never drained the console first"
    );
}
