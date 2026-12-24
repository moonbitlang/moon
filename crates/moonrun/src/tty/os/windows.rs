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

use std::os::windows::io::{
    AsRawHandle, BorrowedHandle, FromRawHandle, IntoRawHandle, OwnedHandle,
};

use windows_sys::Win32::Foundation::{
    ERROR_OPERATION_ABORTED, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Console::*;
use windows_sys::Win32::System::Threading::{INFINITE, WaitForMultipleObjects};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_MENU;
use windows_sys::core::BOOL;

use super::super::TtyResources;
use crate::async_host::{AsyncHostError, AsyncHostResult};
use crate::resource::Resource;
use crate::thread_pool::with_cancellable_region;
use crate::upstream::ported_fns;

// <https://learn.microsoft.com/windows/console/readconsoleinputex>: exported by
// kernel32 but absent from the SDK headers and import libraries, hence from
// windows-sys. `windows_link` binds it without an import library.
windows_link::link!("kernel32.dll" "system" fn ReadConsoleInputExW(
    input: HANDLE,
    buffer: *mut INPUT_RECORD,
    length: u32,
    read: *mut u32,
    flags: u16,
) -> BOOL);

/// Return immediately, even if the input buffer has no events.
const CONSOLE_READ_NOWAIT: u16 = 0x0002;

/// `TTY_READ_RESIZED` in the native runtime: the wait ended because the
/// window was resized, and no input was consumed.
const TTY_READ_RESIZED: i64 = -1;

/// Two console modes, input then output, as little-endian `u32`.
pub(in crate::tty) const STATE_SIZE: usize = 2 * std::mem::size_of::<u32>();

fn last_error() -> AsyncHostError {
    AsyncHostError::Native(
        std::io::Error::last_os_error()
            .raw_os_error()
            .filter(|&code| code != 0)
            .unwrap_or(1),
    )
}

/// # Safety
///
/// `name` must point to a NUL-terminated UTF-16 string.
unsafe fn open_console(name: *const u16) -> AsyncHostResult<OwnedHandle> {
    let handle = unsafe {
        CreateFileW(
            name,
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(last_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

pub(in crate::tty) fn open() -> AsyncHostResult<TtyResources> {
    // SAFETY: `w!` produces NUL-terminated static UTF-16 strings.
    let input = unsafe { open_console(windows_sys::w!("CONIN$")) }?;
    let output = unsafe { open_console(windows_sys::w!("CONOUT$")) }?;
    Ok(TtyResources {
        input: Resource::new(input.into_raw_handle()),
        output: Resource::new(output.into_raw_handle()),
    })
}

fn get_mode(handle: BorrowedHandle<'_>) -> AsyncHostResult<u32> {
    let mut mode = 0;
    if unsafe { GetConsoleMode(handle.as_raw_handle(), &mut mode) } == 0 {
        return Err(last_error());
    }
    Ok(mode)
}

fn set_mode(handle: BorrowedHandle<'_>, mode: u32) -> AsyncHostResult<()> {
    if unsafe { SetConsoleMode(handle.as_raw_handle(), mode) } == 0 {
        return Err(last_error());
    }
    Ok(())
}

/// Each record produces at most one UTF-16 code unit.
fn records_to_text(records: &[INPUT_RECORD], text: &mut Vec<u16>) -> bool {
    let mut resized = false;
    for record in records {
        match u32::from(record.EventType) {
            KEY_EVENT => {
                // EventType selects the active union member.
                let key = unsafe { record.Event.KeyEvent };
                let unit = unsafe { key.uChar.UnicodeChar };
                // conhost synthesizes the records of VT input with scan code 0,
                // including NUL from Ctrl+Space, Ctrl+2 and Ctrl+@.
                let nul = key.wVirtualScanCode == 0;
                // Alt+Numpad and non-BMP characters can arrive on Alt key-up.
                if (unit != 0 || nul) && (key.bKeyDown != 0 || key.wVirtualKeyCode == VK_MENU) {
                    text.push(unit);
                }
            }
            WINDOW_BUFFER_SIZE_EVENT => resized = true,
            _ => {}
        }
    }
    resized
}

ported_fns! {
    #[ported(runtime = "tty.c", original = "moonbit_rt_tty_get_state")]
    pub(in crate::tty) fn get_state(
        input: &Resource,
        output: &Resource,
    ) -> AsyncHostResult<Vec<u8>> {
        let input = input.as_handle()?;
        let output = output.as_handle()?;
        let mut state = Vec::with_capacity(STATE_SIZE);
        state.extend_from_slice(&get_mode(input)?.to_le_bytes());
        state.extend_from_slice(&get_mode(output)?.to_le_bytes());
        Ok(state)
    }

    #[ported(runtime = "tty.c", original = "moonbit_rt_tty_set_state")]
    pub(in crate::tty) fn set_state(
        input: &Resource,
        output: &Resource,
        state: &[u8],
    ) -> AsyncHostResult<()> {
        let input = input.as_handle()?;
        let output = output.as_handle()?;
        let state: &[u8; STATE_SIZE] = state.try_into().map_err(|_| AsyncHostError::Inval)?;
        let input_mode = u32::from_le_bytes(state[..4].try_into().unwrap());
        let output_mode = u32::from_le_bytes(state[4..].try_into().unwrap());
        set_mode(input, input_mode)?;
        set_mode(output, output_mode)
    }

    #[ported(runtime = "tty.c", original = "moonbit_rt_tty_size")]
    pub(in crate::tty) fn size(output: &Resource) -> AsyncHostResult<i64> {
        let output = output.as_handle()?;
        let mut info = unsafe { std::mem::zeroed::<CONSOLE_SCREEN_BUFFER_INFO>() };
        if unsafe { GetConsoleScreenBufferInfo(output.as_raw_handle(), &mut info) } == 0 {
            return Err(last_error());
        }
        // dwSize includes scrollback; srWindow describes the visible viewport.
        let rows = i64::from(info.srWindow.Bottom) - i64::from(info.srWindow.Top) + 1;
        let cols = i64::from(info.srWindow.Right) - i64::from(info.srWindow.Left) + 1;
        Ok((rows << 32) | cols)
    }

    #[ported(runtime = "tty.c", original = [
        "read_console_input_job_worker",
        "encode_input_records",
    ])]
    pub(in crate::tty) fn read_console_input(
        input: &Resource,
        cancel: &Resource,
        len: u32,
        result: &mut Option<Vec<u16>>,
        resized: &mut bool,
    ) -> AsyncHostResult<i64> {
        const MAX_RECORDS: usize = 256;
        // As in native, `len` is a UTF-16 buffer capacity, and the records read
        // must fit in that buffer, though the host keeps them in its own array.
        // A record produces at most one code unit.
        const INPUT_RECORD_UNITS: u32 =
            (std::mem::size_of::<INPUT_RECORD>() / std::mem::size_of::<u16>()) as u32;
        let max_records = (len / INPUT_RECORD_UNITS).min(MAX_RECORDS as u32);
        // Reading no records would spin on the signaled console. Reject it before
        // waiting.
        if max_records == 0 {
            return Err(AsyncHostError::Inval);
        }
        let input = input.as_handle()?.as_raw_handle();
        let cancel = cancel.as_handle()?.as_raw_handle();
        let mut records = unsafe { std::mem::zeroed::<[INPUT_RECORD; MAX_RECORDS]>() };
        let mut text = Vec::with_capacity(max_records as usize);
        loop {
            with_cancellable_region(|| {
                let handles = [input, cancel];
                match unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) } {
                    WAIT_OBJECT_0 => Ok(()),
                    ret if ret == WAIT_OBJECT_0 + 1 => {
                        Err(AsyncHostError::Native(ERROR_OPERATION_ABORTED as i32))
                    }
                    _ => Err(last_error()),
                }
            })?;
            // Another reader of the console can drain it after the wakeup. A
            // blocking read would then wait for more input, out of reach of the
            // cancellation event, so read without waiting and wait again if the
            // console is empty.
            let mut count = 0;
            if unsafe {
                ReadConsoleInputExW(
                    input,
                    records.as_mut_ptr(),
                    max_records,
                    &mut count,
                    CONSOLE_READ_NOWAIT,
                )
            } == 0
            {
                return Err(last_error());
            }
            *resized = records_to_text(&records[..count as usize], &mut text);
            if !text.is_empty() || *resized {
                let ret = if text.is_empty() {
                    TTY_READ_RESIZED
                } else {
                    text.len() as i64
                };
                *result = Some(text);
                return Ok(ret);
            }
        }
    }
}
