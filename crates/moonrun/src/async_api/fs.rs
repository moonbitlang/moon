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

use crate::async_host::{AsyncHostError, AsyncHostResult, write_u16};
use crate::filesystem::directory_entries as dir;
#[cfg(target_os = "linux")]
use crate::filesystem::watch as watch_inotify;
#[cfg(target_os = "macos")]
use crate::filesystem::watch as watch_kqueue;
#[cfg(windows)]
use crate::filesystem::watch as watch_windows;

use super::context::ImportContext;
use super::os_string::encode_guest_units;
use super::provenance::ported_imports;

#[cfg(unix)]
fn create_watcher(context: &ImportContext<'_>) -> u64 {
    match context.host.create_file_watcher() {
        Ok(handle) => handle,
        Err(error) => {
            context.host.record_error(error);
            context.host.invalid_fd()
        }
    }
}

#[cfg(unix)]
fn fetch_watch_event(context: &ImportContext<'_>, watcher: u64, buffer: u64, len: u32) -> i32 {
    let result = context.host.with_resource(watcher, |watcher| {
        context.host.buffers().with_buffer_mut(buffer, |buffer| {
            crate::filesystem::watch::fetch_event(watcher, buffer, len)
        })
    });
    match result {
        Ok(n) => n,
        Err(error) => {
            context.host.record_error(error);
            -1
        }
    }
}

ported_imports! {
pub(super) fn get_tmp_path_len(context: &mut ImportContext<'_>) -> i32 {
    match context
        .filesystem()
        .temp_dir()
        .map_err(AsyncHostError::from)
        .and_then(|path| encode_guest_units(&path))
        .and_then(|units| i32::try_from(units.len()).map_err(|_| AsyncHostError::Fault))
    {
        Ok(len) => len,
        Err(error) => {
            context.host.record_error(error);
            -1
        }
    }
}

#[ported(source = "src/fs/stub.c")]
pub(super) fn get_tmp_path(context: &mut ImportContext<'_>, ptr: u32, len: u32) -> i32 {
    let result = (|| {
        let path = context.filesystem().temp_dir()?;
        let units = encode_guest_units(&path)?;
        let len = usize::try_from(len).map_err(|_| AsyncHostError::Fault)?;
        if len != units.len() {
            return Err(AsyncHostError::Inval);
        }
        context.with_memory_mut(|memory| write_u16(memory, ptr, &units))
    })();
    zero_or_minus_one(context, result)
}

// Deprecated: this was a host-buffer test helper, not an upstream Wasm import.
// Guests should use fs/get_tmp_path_len and fs/get_tmp_path.
pub(super) fn get_tmp_path_buffer(context: &mut ImportContext<'_>) -> AsyncHostResult<u64> {
    let path = context.filesystem().temp_dir()?;
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStringExt;
        let mut bytes = path.into_vec();
        bytes.push(0);
        bytes
    };
    #[cfg(windows)]
    let bytes = {
        use std::os::windows::ffi::OsStrExt;
        path.encode_wide().chain([0]).flat_map(u16::to_ne_bytes).collect::<Vec<_>>()
    };
    Ok(context.host.buffers().publish(bytes.into_boxed_slice()))
}

#[ported(source = "src/internal/fd_util/stub.c")]
pub(super) fn close_fd(context: &mut ImportContext<'_>, fd: u64) -> i32 {
    zero_or_minus_one(context, context.host.close_fd(fd))
}

#[ported(source = "src/fs/dir.c")]
pub(super) fn dir_buffer_min_size(_context: &mut ImportContext<'_>) -> u32 {
    dir::buffer_min_size()
}

#[ported(source = "src/fs/dir.c")]
pub(super) fn dir_entry_length(
    context: &mut ImportContext<'_>,
    buf: u64,
    offset: u32,
) -> AsyncHostResult<u32> {
    context.host
        .buffers()
        .with_buffer(buf, |buf| dir::entry_length(buf, offset))
}

#[ported(source = "src/fs/dir.c")]
pub(super) fn dir_entry_name_len(
    context: &mut ImportContext<'_>,
    buf: u64,
    offset: u32,
) -> AsyncHostResult<u32> {
    context.host
        .buffers()
        .with_buffer(buf, |buf| dir::entry_name_len(buf, offset))
}

#[ported(source = "src/fs/dir.c")]
pub(super) fn dir_entry_name_offset(
    context: &mut ImportContext<'_>,
    buf: u64,
    offset: u32,
) -> AsyncHostResult<u32> {
    context.host
        .buffers()
        .with_buffer(buf, |buf| dir::entry_name_offset(buf, offset))
}

#[ported(source = "src/fs/dir.c")]
pub(super) fn dir_entry_is_dir(
    context: &mut ImportContext<'_>,
    buf: u64,
    offset: u32,
) -> AsyncHostResult<i32> {
    context.host
        .buffers()
        .with_buffer(buf, |buf| dir::entry_is_dir(buf, offset))
}

#[ported(source = "src/fs/dir.c")]
pub(super) fn dir_entry_is_hidden(
    context: &mut ImportContext<'_>,
    buf: u64,
    offset: u32,
) -> AsyncHostResult<i32> {
    context.host
        .buffers()
        .with_buffer(buf, |buf| dir::entry_is_hidden(buf, offset))
        .map(|value| if value { 1 } else { 0 })
}

#[ported(source = "src/fs/dir.c")]
pub(super) fn dir_entry_file_id(
    context: &mut ImportContext<'_>,
    buf: u64,
    offset: u32,
) -> AsyncHostResult<u64> {
    context.host
        .buffers()
        .with_buffer(buf, |buf| dir::entry_file_id(buf, offset))
}

#[ported(
    source = "src/fs/watch_inotify.c",
    original = "moonbitlang_async_inotify_create"
)]
#[cfg(target_os = "linux")]
pub(super) fn inotify_create(context: &mut ImportContext<'_>) -> u64 {
    create_watcher(context)
}

#[ported(
    source = "src/fs/watch_inotify.c",
    original = "moonbitlang_async_inotify_remove_file"
)]
#[cfg(target_os = "linux")]
pub(super) fn inotify_remove_file(
    context: &mut ImportContext<'_>,
    watcher: u64,
    wd: u64,
) -> i32 {
    let result = (|| {
        let wd = i32::try_from(wd).map_err(|_| AsyncHostError::Inval)?;
        context.host.with_resource(watcher, |watcher| watch_inotify::remove_file(watcher, wd))
    })();
    zero_or_minus_one(context, result)
}

#[ported(
    source = "src/fs/watch_inotify.c",
    original = "moonbitlang_async_inotify_event_buffer_size"
)]
#[cfg(target_os = "linux")]
pub(super) fn inotify_event_buffer_size(_context: &mut ImportContext<'_>) -> u32 {
    watch_inotify::event_buffer_size()
}

#[ported(
    source = "src/fs/watch_inotify.c",
    original = "moonbitlang_async_inotify_fetch_event"
)]
#[cfg(target_os = "linux")]
pub(super) fn inotify_fetch_event(
    context: &mut ImportContext<'_>,
    watcher: u64,
    buffer: u64,
    len: u32,
) -> i32 {
    fetch_watch_event(context, watcher, buffer, len)
}

#[ported(
    source = "src/fs/watch_inotify.c",
    original = "moonbitlang_async_inotify_event_get_size"
)]
#[cfg(target_os = "linux")]
pub(super) fn inotify_event_get_size(
    context: &mut ImportContext<'_>,
    buffer: u64,
    offset: u32,
) -> AsyncHostResult<u32> {
    context
        .host
        .buffers()
        .with_buffer(buffer, |buffer| watch_inotify::event_get_size(buffer, offset))
}

#[ported(
    source = "src/fs/watch_inotify.c",
    original = "moonbitlang_async_inotify_event_get_wd"
)]
#[cfg(target_os = "linux")]
pub(super) fn inotify_event_get_wd(
    context: &mut ImportContext<'_>,
    buffer: u64,
    offset: u32,
) -> AsyncHostResult<u64> {
    context.host.buffers().with_buffer(buffer, |buffer| {
        let wd = watch_inotify::event_get_wd(buffer, offset)?;
        Ok(i64::from(wd) as u64)
    })
}

#[ported(
    source = "src/fs/watch_inotify.c",
    original = "moonbitlang_async_inotify_event_has_relevant_event"
)]
#[cfg(target_os = "linux")]
pub(super) fn inotify_event_has_relevant_event(
    context: &mut ImportContext<'_>,
    buffer: u64,
    offset: u32,
) -> AsyncHostResult<i32> {
    context.host.buffers().with_buffer(buffer, |buffer| {
        watch_inotify::event_has_relevant_event(buffer, offset).map(i32::from)
    })
}

#[ported(
    source = "src/fs/watch_inotify.c",
    original = "moonbitlang_async_inotify_event_has_overflow"
)]
#[cfg(target_os = "linux")]
pub(super) fn inotify_event_has_overflow(
    context: &mut ImportContext<'_>,
    buffer: u64,
    offset: u32,
) -> AsyncHostResult<i32> {
    context.host.buffers().with_buffer(buffer, |buffer| {
        watch_inotify::event_has_overflow(buffer, offset).map(i32::from)
    })
}

#[ported(
    source = "src/fs/watch_inotify.c",
    original = "moonbitlang_async_inotify_event_has_ignore"
)]
#[cfg(target_os = "linux")]
pub(super) fn inotify_event_has_ignore(
    context: &mut ImportContext<'_>,
    buffer: u64,
    offset: u32,
) -> AsyncHostResult<i32> {
    context.host.buffers().with_buffer(buffer, |buffer| {
        watch_inotify::event_has_ignore(buffer, offset).map(i32::from)
    })
}

#[ported(
    source = "src/fs/watch_kqueue.c",
    original = "moonbitlang_async_kqueue_watcher_create"
)]
#[cfg(target_os = "macos")]
pub(super) fn kqueue_watcher_create(context: &mut ImportContext<'_>) -> u64 {
    create_watcher(context)
}

#[ported(
    source = "src/fs/watch_kqueue.c",
    original = "moonbitlang_async_kqueue_watcher_buffer_size"
)]
#[cfg(target_os = "macos")]
pub(super) fn kqueue_watcher_buffer_size(_context: &mut ImportContext<'_>) -> u32 {
    watch_kqueue::buffer_size()
}

#[ported(
    source = "src/fs/watch_kqueue.c",
    original = "moonbitlang_async_kqueue_watcher_add_file"
)]
#[cfg(target_os = "macos")]
pub(super) fn kqueue_watcher_add_file(
    context: &mut ImportContext<'_>,
    kqueue: u64,
    file: u64,
    // Retained for the guest ABI; kqueue registers NOTE_WRITE for both kinds.
    _is_dir: i32,
) -> i32 {
    zero_or_minus_one(
        context,
        context.host.kqueue_watcher_add_file(kqueue, file),
    )
}

#[ported(
    source = "src/fs/watch_kqueue.c",
    original = "moonbitlang_async_kqueue_watcher_fetch_event"
)]
#[cfg(target_os = "macos")]
pub(super) fn kqueue_watcher_fetch_event(
    context: &mut ImportContext<'_>,
    kqueue: u64,
    buffer: u64,
    len: u32,
) -> i32 {
    fetch_watch_event(context, kqueue, buffer, len)
}

#[ported(
    source = "src/fs/watch_kqueue.c",
    original = "moonbitlang_async_kqueue_watcher_event_get_fd"
)]
#[cfg(target_os = "macos")]
pub(super) fn kqueue_watcher_event_get_fd(
    context: &mut ImportContext<'_>,
    buffer: u64,
    index: u32,
) -> AsyncHostResult<u64> {
    context
        .host
        .buffers()
        .with_buffer(buffer, |buffer| watch_kqueue::event_get_fd(buffer, index))
}

#[ported(
    source = "src/fs/watch_kqueue.c",
    original = "moonbitlang_async_kqueue_watcher_event_has_modify"
)]
#[cfg(target_os = "macos")]
pub(super) fn kqueue_watcher_event_has_modify(
    context: &mut ImportContext<'_>,
    buffer: u64,
    index: u32,
) -> AsyncHostResult<i32> {
    context.host.buffers().with_buffer(buffer, |buffer| {
        watch_kqueue::event_has_modify(buffer, index).map(i32::from)
    })
}

#[cfg(windows)]
pub(super) fn windows_watcher_buffer_new(context: &mut ImportContext<'_>) -> u64 {
    context.host.buffers().allocate_windows_watcher()
}

#[cfg(windows)]
pub(super) fn windows_watcher_buffer_free(
    context: &mut ImportContext<'_>,
    buffer: u64,
) -> AsyncHostResult<()> {
    context.host.buffers().free_windows_watcher(buffer)
}

#[ported(
    source = "src/fs/watch_windows.c",
    original = "moonbitlang_async_watcher_event_get_size"
)]
#[cfg(windows)]
pub(super) fn watcher_event_get_size(
    context: &mut ImportContext<'_>,
    buffer: u64,
    offset: u32,
) -> AsyncHostResult<u32> {
    context
        .host
        .buffers().with_windows_watcher(buffer, |buffer| {
            watch_windows::event_get_size(buffer, offset)
        })
}

#[ported(
    source = "src/fs/watch_windows.c",
    original = "moonbitlang_async_watcher_event_is_modify_event"
)]
#[cfg(windows)]
pub(super) fn watcher_event_is_modify(
    context: &mut ImportContext<'_>,
    buffer: u64,
    offset: u32,
) -> AsyncHostResult<i32> {
    context.host.buffers().with_windows_watcher(buffer, |buffer| {
        watch_windows::event_is_modify(buffer, offset).map(i32::from)
    })
}

#[cfg(windows)]
pub(super) fn watcher_event_path_len(
    context: &mut ImportContext<'_>,
    buffer: u64,
    offset: u32,
) -> AsyncHostResult<u32> {
    context
        .host
        .buffers().with_windows_watcher(buffer, |buffer| {
            watch_windows::event_path_len(buffer, offset)
        })
}

#[cfg(windows)]
pub(super) fn watcher_event_path_copy(
    context: &mut ImportContext<'_>,
    buffer: u64,
    offset: u32,
    out: u32,
    out_len: u32,
) -> AsyncHostResult<()> {
    let path = context
        .host
        .buffers().with_windows_watcher(buffer, |buffer| {
            watch_windows::event_path_units(buffer, offset)
        })?;
    if usize::try_from(out_len).map_err(|_| AsyncHostError::Fault)? != path.len() {
        return Err(AsyncHostError::Inval);
    }
    context.with_memory_mut(|memory| write_u16(memory, out, &path))
}

#[cfg(windows)]
pub(super) fn watcher_event_has_file_ids(
    context: &mut ImportContext<'_>,
    buffer: u64,
) -> AsyncHostResult<i32> {
    context.host.buffers().with_windows_watcher(buffer, |buffer| {
        watch_windows::event_has_file_ids(buffer).map(i32::from)
    })
}

#[cfg(windows)]
pub(super) fn watcher_event_dirty_file_id(
    context: &mut ImportContext<'_>,
    buffer: u64,
    offset: u32,
) -> AsyncHostResult<u64> {
    context.host.buffers().with_windows_watcher(buffer, |buffer| {
        watch_windows::event_dirty_file_id(buffer, offset)
    })
}

#[ported(source = "src/fs/stub.c")]
pub(super) fn errno_is_lock_violation(_context: &mut ImportContext<'_>, errno: i32) -> i32 {
    if crate::filesystem::errno_is_lock_violation(errno) {
        1
    } else {
        0
    }
}

#[ported(source = "src/fs/stub.c")]
pub(super) fn try_lock_file(context: &mut ImportContext<'_>, fd: u64, exclusive: i32) -> i32 {
    zero_or_minus_one(context, context.host.try_lock_file(fd, exclusive != 0))
}

#[ported(source = "src/fs/stub.c")]
pub(super) fn unlock_file(context: &mut ImportContext<'_>, fd: u64) -> i32 {
    zero_or_minus_one(context, context.host.unlock_file(fd))
}

fn zero_or_minus_one(context: &ImportContext<'_>, result: AsyncHostResult<()>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(error) => {
            context.host.record_error(error);
            -1
        }
    }
}

}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    use super::{inotify_create as create, inotify_fetch_event as fetch};
    #[cfg(target_os = "macos")]
    use super::{kqueue_watcher_create as create, kqueue_watcher_fetch_event as fetch};
    use crate::runtime::{Executable, Runtime, RuntimeConfig};

    #[test]
    fn watcher_imports_preserve_handle_and_buffer_errors() {
        let runtime = Runtime::new(
            RuntimeConfig::default(),
            Executable::unavailable(),
            crate::signal_channel().1,
        )
        .unwrap();
        let host = runtime.async_host();
        let mut context = ImportContext {
            host,
            filesystem: runtime.filesystem(),
            memory: Err(AsyncHostError::Fault),
            termination_request: &Default::default(),
        };
        let watcher = create(&mut context);
        let buffer = host.buffers().allocate(64).unwrap();
        assert_eq!(fetch(&mut context, watcher, buffer, 64), 0);
        assert_eq!(fetch(&mut context, watcher, buffer, 65), -1);
        assert_eq!(host.get_errno(), libc::EFAULT);

        // Stdio has a valid guest handle but cannot be borrowed as a watcher.
        // Resolve the buffer handle before that check, and its length after it.
        let stdin = host.std_handle(0).unwrap();
        assert_eq!(fetch(&mut context, stdin, buffer, 65), -1);
        assert_eq!(host.get_errno(), libc::EINVAL);
        host.buffers().free(buffer).unwrap();
        assert_eq!(fetch(&mut context, stdin, buffer, 65), -1);
        assert_eq!(host.get_errno(), libc::EBADF);

        host.close_fd(watcher).unwrap();
        assert_eq!(
            host.acquire_resource(watcher).unwrap_err(),
            AsyncHostError::Badf
        );
        #[cfg(target_os = "linux")]
        {
            assert_eq!(inotify_remove_file(&mut context, watcher, u64::MAX), -1);
            assert_eq!(host.get_errno(), libc::EINVAL);
            assert_eq!(inotify_remove_file(&mut context, watcher, 0), -1);
            assert_eq!(host.get_errno(), libc::EBADF);
        }
    }
}
