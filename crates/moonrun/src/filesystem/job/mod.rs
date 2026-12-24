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

//! Filesystem-owned Job state submitted to moonrun's shared thread pool.

mod console;
mod request;
mod runner;
mod stat;
mod stat_layout;

use super::metadata::legacy::FileTimeResult;

use std::ffi::{OsStr, OsString};

use crate::async_host::buffers::CBufferLease;
use crate::async_host::{AsyncHostError, AsyncHostResult};
use crate::filesystem::{FsPath, HostFs, raw_file_handle};
use crate::guest_memory::GuestMemory;
use crate::resource::{Resource, ResourcePublication, ResourceRef};

use request::{FlockRequest, ReadRequest, WriteRequest};
use stat_layout::{PackedStat, STAT_DEVICE_ID, STAT_FILE_ID, STAT_FILE_KIND, StatRequest};

struct CancellableIo;

impl super::os::BlockingIo for CancellableIo {
    fn run<T>(&self, operation: impl FnOnce() -> std::io::Result<T>) -> std::io::Result<T> {
        // Keep the worker's region scoped to each syscall, including a named-pipe
        // retry, rather than exposing its thread-local cancellation guard.
        crate::thread_pool::with_cancellable_region(|| Ok(operation()))
            .map_err(|error| std::io::Error::from_raw_os_error(error.errno()))?
    }
}

pub(crate) const STAT_OPEN_IDENTITY: u32 = stat_layout::STAT_OPEN_IDENTITY;

#[derive(Debug)]
pub(crate) struct OpenJobResult {
    pub(crate) resource: ResourcePublication,
    stat: PackedStat,
}

#[derive(Debug)]
enum RealpathJobResult {
    // The completed Job owns the native path until the guest requests it.
    Unpublished(Box<[u8]>),
    // The host c_buffer table owns the path and the Job finalizer releases it.
    Published(u64),
}

#[derive(Debug)]
pub(crate) struct Job {
    kind: Kind,
}

#[derive(Debug)]
enum Kind {
    Open {
        parent: Option<ResourceRef>,
        filename: OsString,
        access: i32,
        create_mode: i32,
        append: bool,
        sync: i32,
        mode: i32,
        request: StatRequest,
        result: Option<OpenJobResult>,
    },
    Fstatx {
        file: Option<ResourceRef>,
        request: StatRequest,
        result: Option<PackedStat>,
    },
    Statx {
        parent: Option<ResourceRef>,
        path: OsString,
        request: StatRequest,
        follow_symlink: bool,
        result: Option<PackedStat>,
    },
    Read {
        file: Option<ResourceRef>,
        len: u32,
        position: i64,
        result: Option<Vec<u8>>,
    },
    Write {
        file: Option<ResourceRef>,
        data: Vec<u8>,
        position: i64,
    },
    ReadConsole {
        file: Option<ResourceRef>,
        len: u32,
        result: Option<Vec<u16>>,
    },
    WriteConsole {
        file: Option<ResourceRef>,
        data: Vec<u16>,
    },
    ReadConsoleInput {
        input: Option<ResourceRef>,
        // Set by cancellation, created along with the Job.
        #[cfg(windows)]
        cancel: ResourceRef,
        len: u32,
        result: Option<Vec<u16>>,
        // A resize read along with the returned input.
        resized: bool,
    },
    FileKindByPath {
        parent: Option<ResourceRef>,
        path: OsString,
        follow_symlink: bool,
    },
    FileSize {
        file: Option<ResourceRef>,
        result: i64,
    },
    FileTime {
        file: Option<ResourceRef>,
        result: Option<FileTimeResult>,
    },
    FileTimeByPath {
        path: OsString,
        follow_symlink: bool,
        result: Option<FileTimeResult>,
    },
    Access {
        path: OsString,
        access: i32,
    },
    Chmod {
        path: OsString,
        mode: i32,
    },
    Fsync {
        file: Option<ResourceRef>,
        only_data: bool,
    },
    Flock {
        file: Option<ResourceRef>,
        exclusive: bool,
    },
    Remove {
        path: OsString,
    },
    RemoveAt {
        parent: Option<ResourceRef>,
        path: OsString,
    },
    Rename {
        old_path: OsString,
        new_path: OsString,
        replace: bool,
    },
    Symlink {
        target: OsString,
        path: OsString,
        force_symlink: bool,
    },
    Mkdir {
        path: OsString,
        mode: i32,
    },
    Rmdir {
        path: OsString,
    },
    Readdir {
        dir: Option<ResourceRef>,
        buffer: Option<CBufferLease>,
        len: u32,
        restart: bool,
    },
    #[cfg(target_os = "linux")]
    InotifyAddWatch {
        inotify: Option<ResourceRef>,
        path: OsString,
        is_dir: bool,
    },
    Realpath {
        path: OsString,
        result: Option<RealpathJobResult>,
    },
}

impl Job {
    // Unlike native, validate the stat layout before opening can create or
    // truncate a file. Adapters preserve the Job-error protocol by turning
    // rejection into an already-failed Job.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open(
        parent: Option<ResourceRef>,
        filename: OsString,
        access: i32,
        create_mode: i32,
        append: bool,
        sync: i32,
        mode: i32,
        stat_request: u32,
        stat_result_len: u32,
    ) -> AsyncHostResult<Self> {
        Ok(Self {
            kind: Kind::Open {
                parent,
                filename: truncate_at_nul(filename),
                access,
                create_mode,
                append,
                sync,
                mode,
                request: StatRequest::new(stat_request, stat_result_len)?,
                result: None,
            },
        })
    }

    pub(crate) fn open_legacy(
        filename: OsString,
        access: i32,
        create_mode: i32,
        append: bool,
        sync: i32,
        mode: i32,
    ) -> Self {
        Self {
            kind: Kind::Open {
                parent: None,
                filename: truncate_at_nul(filename),
                access,
                create_mode,
                append,
                sync,
                mode,
                request: StatRequest::open_identity(),
                result: None,
            },
        }
    }

    pub(crate) fn fstatx(
        file: ResourceRef,
        stat_request: u32,
        stat_result_len: u32,
    ) -> AsyncHostResult<Self> {
        Ok(Self {
            kind: Kind::Fstatx {
                file: Some(file),
                request: StatRequest::new(stat_request, stat_result_len)?,
                result: None,
            },
        })
    }

    pub(crate) fn statx(
        parent: Option<ResourceRef>,
        path: OsString,
        stat_request: u32,
        stat_result_len: u32,
        follow_symlink: bool,
    ) -> AsyncHostResult<Self> {
        Ok(Self {
            kind: Kind::Statx {
                parent,
                path,
                request: StatRequest::new(stat_request, stat_result_len)?,
                follow_symlink,
                result: None,
            },
        })
    }

    pub(crate) fn read(file: ResourceRef, len: u32, position: i64) -> Self {
        Self {
            kind: Kind::Read {
                file: Some(file),
                len,
                position,
                result: None,
            },
        }
    }

    pub(crate) fn write(file: ResourceRef, data: Vec<u8>, position: i64) -> Self {
        Self {
            kind: Kind::Write {
                file: Some(file),
                data,
                position,
            },
        }
    }

    pub(crate) fn read_console(file: ResourceRef, len: u32) -> Self {
        Self {
            kind: Kind::ReadConsole {
                file: Some(file),
                len,
                result: None,
            },
        }
    }

    pub(crate) fn write_console(file: ResourceRef, data: Vec<u16>) -> Self {
        Self {
            kind: Kind::WriteConsole {
                file: Some(file),
                data,
            },
        }
    }

    pub(crate) fn read_console_input(input: ResourceRef, len: u32) -> AsyncHostResult<Self> {
        Ok(Self {
            kind: Kind::ReadConsoleInput {
                input: Some(input),
                #[cfg(windows)]
                cancel: std::sync::Arc::new(crate::thread_pool::make_cancel_event()?),
                len,
                result: None,
                resized: false,
            },
        })
    }

    pub(crate) fn file_kind_by_path(
        parent: Option<ResourceRef>,
        path: OsString,
        follow_symlink: bool,
    ) -> Self {
        Self {
            kind: Kind::FileKindByPath {
                parent,
                path,
                follow_symlink,
            },
        }
    }

    pub(crate) fn file_size(file: ResourceRef) -> Self {
        Self {
            kind: Kind::FileSize {
                file: Some(file),
                result: 0,
            },
        }
    }

    pub(crate) fn file_time(file: ResourceRef) -> Self {
        Self {
            kind: Kind::FileTime {
                file: Some(file),
                result: None,
            },
        }
    }

    pub(crate) fn file_time_by_path(path: OsString, follow_symlink: bool) -> Self {
        Self {
            kind: Kind::FileTimeByPath {
                path,
                follow_symlink,
                result: None,
            },
        }
    }

    pub(crate) fn access(path: OsString, access: i32) -> Self {
        Self {
            kind: Kind::Access { path, access },
        }
    }

    pub(crate) fn chmod(path: OsString, mode: i32) -> Self {
        Self {
            kind: Kind::Chmod { path, mode },
        }
    }

    pub(crate) fn fsync(file: ResourceRef, only_data: bool) -> Self {
        Self {
            kind: Kind::Fsync {
                file: Some(file),
                only_data,
            },
        }
    }

    pub(crate) fn flock(file: ResourceRef, exclusive: bool) -> Self {
        Self {
            kind: Kind::Flock {
                file: Some(file),
                exclusive,
            },
        }
    }

    pub(crate) fn remove(path: OsString) -> Self {
        Self {
            kind: Kind::Remove { path },
        }
    }

    pub(crate) fn remove_at(parent: Option<ResourceRef>, path: OsString) -> Self {
        Self {
            kind: Kind::RemoveAt {
                parent,
                path: truncate_at_nul(path),
            },
        }
    }

    pub(crate) fn rename(old_path: OsString, new_path: OsString, replace: bool) -> Self {
        Self {
            kind: Kind::Rename {
                old_path,
                new_path,
                replace,
            },
        }
    }

    pub(crate) fn symlink(target: OsString, path: OsString, force_symlink: bool) -> Self {
        Self {
            kind: Kind::Symlink {
                target,
                path,
                force_symlink,
            },
        }
    }

    pub(crate) fn mkdir(path: OsString, mode: i32) -> Self {
        Self {
            kind: Kind::Mkdir { path, mode },
        }
    }

    pub(crate) fn rmdir(path: OsString) -> Self {
        Self {
            kind: Kind::Rmdir { path },
        }
    }

    pub(crate) fn readdir(dir: ResourceRef, buffer: CBufferLease, len: u32, restart: bool) -> Self {
        Self {
            kind: Kind::Readdir {
                dir: Some(dir),
                buffer: Some(buffer),
                len,
                restart,
            },
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn inotify_add_watch(inotify: ResourceRef, path: OsString, is_dir: bool) -> Self {
        Self {
            kind: Kind::InotifyAddWatch {
                inotify: Some(inotify),
                path,
                is_dir,
            },
        }
    }

    pub(crate) fn realpath(path: OsString) -> Self {
        Self {
            kind: Kind::Realpath { path, result: None },
        }
    }

    pub(crate) fn run(&mut self, filesystem: &HostFs) -> AsyncHostResult<i64> {
        match &mut self.kind {
            Kind::Open {
                parent,
                filename,
                access,
                create_mode,
                append,
                sync,
                mode,
                request,
                result,
            } => runner::run_open_job(
                filesystem,
                parent,
                result,
                filename,
                *access,
                *create_mode,
                *append,
                *sync,
                *mode,
                *request,
            ),
            Kind::Fstatx {
                file,
                request,
                result,
            } => stat::run_fstatx_job(filesystem, file, *request, result),
            Kind::Statx {
                parent,
                path,
                request,
                follow_symlink,
                result,
            } => stat::run_statx_job(filesystem, parent, path, *request, *follow_symlink, result),
            Kind::Read {
                file,
                len,
                position,
                result,
            } => {
                let request = ReadRequest::prepare(filesystem, file, *len, *position)?;
                let bytes = runner::run_read_job(&request)?;
                let count = bytes.len() as i64;
                *result = Some(bytes);
                Ok(count)
            }
            Kind::Write {
                file,
                data,
                position,
            } => {
                let request = WriteRequest::prepare(filesystem, file, data, *position)?;
                runner::run_write_job(&request)
            }
            Kind::ReadConsole { file, len, result } => {
                let request = console::ReadRequest::prepare(filesystem, file, *len)?;
                let units = console::read(&request)?;
                let count = units.len() as i64;
                *result = Some(units);
                Ok(count)
            }
            Kind::WriteConsole { file, data } => {
                let request = console::WriteRequest::prepare(filesystem, file, data)?;
                console::write(&request)
            }
            Kind::ReadConsoleInput {
                input,
                #[cfg(windows)]
                cancel,
                len,
                result,
                resized,
            } => crate::tty::read_console_input(
                filesystem,
                input,
                #[cfg(windows)]
                cancel,
                *len,
                result,
                resized,
            ),
            Kind::FileKindByPath {
                parent,
                path,
                follow_symlink,
            } => runner::run_file_kind_by_path_job(filesystem, parent, path, *follow_symlink),
            Kind::FileSize { file, result } => runner::run_file_size_job(filesystem, file, result),
            Kind::FileTime { file, result } => runner::run_file_time_job(filesystem, file, result),
            Kind::FileTimeByPath {
                path,
                follow_symlink,
                result,
            } => runner::run_file_time_by_path_job(filesystem, path, *follow_symlink, result),
            Kind::Access { path, access } => runner::run_access_job(filesystem, path, *access),
            Kind::Chmod { path, mode } => runner::run_chmod_job(filesystem, path, *mode),
            Kind::Fsync { file, only_data } => runner::run_fsync_job(filesystem, file, *only_data),
            Kind::Flock { file, exclusive } => {
                let request = FlockRequest::prepare(filesystem, file, *exclusive)?;
                runner::run_flock_job(&request)
            }
            Kind::Remove { path } => runner::run_remove_job(filesystem, path),
            Kind::RemoveAt { parent, path } => runner::run_removeat_job(filesystem, parent, path),
            Kind::Rename {
                old_path,
                new_path,
                replace,
            } => runner::run_rename_job(filesystem, old_path, new_path, *replace),
            Kind::Symlink {
                target,
                path,
                force_symlink,
            } => runner::run_symlink_job(filesystem, target, path, *force_symlink),
            Kind::Mkdir { path, mode } => runner::run_mkdir_job(filesystem, path, *mode),
            Kind::Rmdir { path } => runner::run_rmdir_job(filesystem, path),
            Kind::Readdir {
                dir,
                buffer,
                len,
                restart,
            } => runner::run_readdir_job(filesystem, dir, buffer, *len, *restart),
            #[cfg(target_os = "linux")]
            Kind::InotifyAddWatch {
                inotify,
                path,
                is_dir,
            } => runner::run_inotify_add_watch_job(filesystem, inotify, path, *is_dir),
            Kind::Realpath { path, result } => runner::run_realpath_job(filesystem, path, result),
        }
    }

    #[cfg(windows)]
    pub(crate) fn cancellation_resource(&self) -> Option<ResourceRef> {
        match &self.kind {
            Kind::ReadConsoleInput { cancel, .. } => Some(cancel.clone()),
            _ => None,
        }
    }

    pub(crate) fn read_console_input_resized(&self) -> AsyncHostResult<bool> {
        match &self.kind {
            Kind::ReadConsoleInput { resized, .. } => Ok(*resized),
            _ => Err(AsyncHostError::Badf),
        }
    }

    pub(crate) fn take_c_buffer_lease(&mut self) -> Option<CBufferLease> {
        match &mut self.kind {
            Kind::Readdir { buffer, .. } => buffer.take(),
            _ => None,
        }
    }

    pub(crate) fn published_realpath_handle(&self) -> Option<u64> {
        match &self.kind {
            Kind::Realpath {
                result: Some(RealpathJobResult::Published(handle)),
                ..
            } => Some(*handle),
            _ => None,
        }
    }

    pub(crate) fn open_result(&self) -> AsyncHostResult<&OpenJobResult> {
        match &self.kind {
            Kind::Open {
                result: Some(result),
                ..
            } => Ok(result),
            Kind::Open { .. } => Err(AsyncHostError::Inval),
            _ => Err(AsyncHostError::Badf),
        }
    }

    pub(crate) fn open_result_mut(&mut self) -> AsyncHostResult<&mut OpenJobResult> {
        match &mut self.kind {
            Kind::Open {
                result: Some(result),
                ..
            } => Ok(result),
            Kind::Open { .. } => Err(AsyncHostError::Inval),
            _ => Err(AsyncHostError::Badf),
        }
    }

    fn stat_result(&self) -> AsyncHostResult<&PackedStat> {
        match &self.kind {
            Kind::Open {
                result: Some(OpenJobResult { stat: result, .. }),
                ..
            }
            | Kind::Fstatx {
                result: Some(result),
                ..
            }
            | Kind::Statx {
                result: Some(result),
                ..
            } => Ok(result),
            Kind::Open { .. } | Kind::Fstatx { .. } | Kind::Statx { .. } => {
                Err(AsyncHostError::Inval)
            }
            _ => Err(AsyncHostError::Badf),
        }
    }

    pub(crate) fn file_size_result(&self) -> AsyncHostResult<i64> {
        match &self.kind {
            Kind::FileSize { result, .. } => Ok(*result),
            _ => Err(AsyncHostError::Badf),
        }
    }

    pub(crate) fn publish_realpath_result(
        &mut self,
        publish: impl FnOnce(Box<[u8]>) -> u64,
    ) -> AsyncHostResult<u64> {
        match &mut self.kind {
            Kind::Realpath {
                result: Some(RealpathJobResult::Published(handle)),
                ..
            } => Ok(*handle),
            Kind::Realpath { result, .. } => {
                let Some(RealpathJobResult::Unpublished(buffer)) = result.take() else {
                    return Err(AsyncHostError::Inval);
                };
                let handle = publish(buffer);
                *result = Some(RealpathJobResult::Published(handle));
                Ok(handle)
            }
            _ => Err(AsyncHostError::Badf),
        }
    }

    pub(crate) fn copy_read_result(
        &self,
        job_error: i32,
        memory: &mut (impl GuestMemory + ?Sized),
        dst: u32,
        offset: u32,
        len: u32,
    ) -> AsyncHostResult<()> {
        if job_error != 0 {
            return Ok(());
        }
        let Kind::Read {
            result: Some(result),
            ..
        } = &self.kind
        else {
            return Err(AsyncHostError::Badf);
        };
        let dst = dst.checked_add(offset).ok_or(AsyncHostError::Fault)?;
        memory.write_with_capacity(dst, len, result)?;
        Ok(())
    }

    // Console offsets and capacities are UTF-16 code units, not bytes.
    // Copy only after completion, into a newly acquired guest memory view.
    pub(crate) fn copy_read_console_result(
        &self,
        job_error: i32,
        memory: &mut (impl GuestMemory + ?Sized),
        dst: u32,
        offset: u32,
        len: u32,
    ) -> AsyncHostResult<()> {
        if job_error != 0 {
            return Ok(());
        }
        let (Kind::ReadConsole {
            result: Some(result),
            ..
        }
        | Kind::ReadConsoleInput {
            result: Some(result),
            ..
        }) = &self.kind
        else {
            return Err(AsyncHostError::Badf);
        };
        if result.len() > len as usize {
            return Err(AsyncHostError::Fault);
        }
        let offset = offset.checked_mul(2).ok_or(AsyncHostError::Fault)?;
        let dst = dst.checked_add(offset).ok_or(AsyncHostError::Fault)?;
        let len = len.checked_mul(2).ok_or(AsyncHostError::Fault)?;
        let out = memory.read_exact_mut(dst, len)?;
        for (unit, bytes) in result.iter().zip(out.chunks_exact_mut(2)) {
            bytes.copy_from_slice(&unit.to_le_bytes());
        }
        Ok(())
    }

    pub(crate) fn copy_file_time_result(
        &self,
        job_error: i32,
        memory: &mut (impl GuestMemory + ?Sized),
        dst: u32,
    ) -> AsyncHostResult<()> {
        if job_error != 0 {
            return Ok(());
        }
        let result = match &self.kind {
            Kind::FileTime {
                result: Some(result),
                ..
            }
            | Kind::FileTimeByPath {
                result: Some(result),
                ..
            } => result,
            _ => return Err(AsyncHostError::Badf),
        };

        memory.write_exact(dst, &result.encode())?;
        Ok(())
    }

    pub(crate) fn copy_stat_result(
        &self,
        job_error: i32,
        memory: &mut (impl GuestMemory + ?Sized),
        dst: u32,
        dst_len: u32,
    ) -> AsyncHostResult<()> {
        if job_error != 0 {
            return Ok(());
        }
        memory.write_with_capacity(dst, dst_len, self.stat_result()?.as_bytes())?;
        Ok(())
    }

    #[cfg(all(test, unix))]
    pub(crate) fn set_read_result(&mut self, bytes: Vec<u8>) -> AsyncHostResult<()> {
        match &mut self.kind {
            Kind::Read { result, .. } => {
                *result = Some(bytes);
                Ok(())
            }
            _ => Err(AsyncHostError::Badf),
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn set_realpath_result(&mut self, path: Box<[u8]>) -> AsyncHostResult<()> {
        match &mut self.kind {
            Kind::Realpath { result, .. } => {
                *result = Some(RealpathJobResult::Unpublished(path));
                Ok(())
            }
            _ => Err(AsyncHostError::Badf),
        }
    }
}

impl OpenJobResult {
    pub(crate) fn file_kind(&self) -> AsyncHostResult<i32> {
        self.stat
            .scalar(STAT_FILE_KIND)
            .map(|value| value as i32)
            .ok_or(AsyncHostError::Inval)
    }

    pub(crate) fn device_id(&self) -> AsyncHostResult<u64> {
        self.stat
            .scalar(STAT_DEVICE_ID)
            .ok_or(AsyncHostError::Inval)
    }

    pub(crate) fn file_id(&self) -> AsyncHostResult<u64> {
        self.stat.scalar(STAT_FILE_ID).ok_or(AsyncHostError::Inval)
    }
}

// Native open/remove paths end at the first NUL. Interpret that prefix before
// cwd resolution and authorization so policy checks cover the actual OS path.
fn truncate_at_nul(path: OsString) -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        let mut bytes = path.into_vec();
        if let Some(end) = bytes.iter().position(|byte| *byte == 0) {
            bytes.truncate(end);
        }
        OsString::from_vec(bytes)
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        let units: Vec<u16> = path.encode_wide().take_while(|unit| *unit != 0).collect();
        OsString::from_wide(&units)
    }
}

fn job_path<'a>(parent: Option<&Resource>, path: &'a OsStr) -> AsyncHostResult<FsPath<'a>> {
    match parent {
        None => Ok(FsPath::Cwd(path)),
        Some(parent) => Ok(FsPath::AtHandle {
            directory: raw_file_handle(parent)?,
            path,
        }),
    }
}

// Consume an admitted pathname for execution. Directory-relative names stay
// relative to the retained native handle; only unanchored names use Runtime cwd.
fn take_execution_path(
    filesystem: &HostFs,
    parent: Option<&Resource>,
    path: &mut OsString,
) -> OsString {
    let path = std::mem::take(path);
    if parent.is_some() {
        path
    } else {
        filesystem.resolve_path(&path)
    }
}

#[cfg(test)]
pub(crate) fn ported_symbols() -> Vec<crate::upstream::PortedSymbol> {
    [
        runner::PORTED_SYMBOLS,
        console::PORTED_SYMBOLS,
        super::metadata::legacy::PORTED_SYMBOLS,
    ]
    .concat()
}

#[cfg(test)]
pub(crate) fn compat_symbols() -> Vec<crate::upstream::CompatSymbol> {
    [
        runner::COMPAT_SYMBOLS,
        super::metadata::legacy::COMPAT_SYMBOLS,
    ]
    .concat()
}

#[cfg(test)]
mod grant_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_read_result_uses_utf16_units_and_checks_the_entire_destination() {
        let job = Job {
            kind: Kind::ReadConsole {
                file: None,
                len: 3,
                result: Some(vec![0x03bb, 0xd83d, 0xde00]),
            },
        };
        let mut guest = [0xaa; 12];
        job.copy_read_console_result(0, &mut guest, 1, 1, 3)
            .unwrap();
        assert_eq!(&guest[3..9], &[0xbb, 0x03, 0x3d, 0xd8, 0x00, 0xde]);
        assert_eq!(&guest[..3], &[0xaa; 3]);
        assert_eq!(&guest[9..], &[0xaa; 3]);
        for (offset, len) in [(1, 2), (u32::MAX, 3), (0, u32::MAX), (3, 3)] {
            let mut guest = [0xaa; 8];
            assert_eq!(
                job.copy_read_console_result(0, &mut guest, 1, offset, len),
                Err(AsyncHostError::Fault)
            );
            assert_eq!(guest, [0xaa; 8]);
        }
        // A failed/cancelled native read must not expose an uninitialized buffer.
        let failed = Job {
            kind: Kind::ReadConsole {
                file: None,
                len: 3,
                result: None,
            },
        };
        failed
            .copy_read_console_result(1, &mut guest, u32::MAX, u32::MAX, u32::MAX)
            .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn unsupported_console_jobs_release_the_file_and_write_buffer() {
        use std::sync::Arc;

        let fs = HostFs::default();
        let file = Arc::new(Resource::invalid());
        let retained = Arc::downgrade(&file);
        let mut read = Job::read_console(Arc::clone(&file), 2);
        let mut write = Job::write_console(file, vec![0xd83d, 0xde00]);

        // The completed Jobs can outlive their inputs, even on an OS error.
        assert_eq!(read.run(&fs), Err(AsyncHostError::Native(libc::ENOSYS)));
        assert_eq!(write.run(&fs), Err(AsyncHostError::Native(libc::ENOSYS)));
        assert!(retained.upgrade().is_none());
        assert!(matches!(read.kind, Kind::ReadConsole { result: None, .. }));
        assert!(matches!(write.kind, Kind::WriteConsole { data, .. } if data.capacity() == 0));
    }

    #[cfg(unix)]
    #[test]
    fn stdio_directory_grant_does_not_authorize_child_metadata() {
        use crate::filesystem::FileGrant;
        use crate::runtime::{Env, WorkingDirectory};
        use std::sync::Arc;

        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("child"), []).unwrap();
        let parent = Resource::from_file(
            std::fs::File::open(directory.path()).unwrap(),
            FileGrant::STDIO,
        );
        let filesystem = HostFs::with_policy(
            Some(crate::policy::FsPolicy::default()),
            Arc::new(Env::ambient()),
            Arc::new(WorkingDirectory::Ambient),
        );
        let mut job = Job::file_kind_by_path(Some(Arc::new(parent)), "child".into(), true);

        assert_eq!(job.run(&filesystem), Err(AsyncHostError::PermissionDenied));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn inotify_watch_requires_read_policy() {
        use crate::runtime::{Env, WorkingDirectory};
        use std::sync::Arc;

        let file = tempfile::NamedTempFile::new().unwrap();
        let filesystem = HostFs::with_policy(
            Some(crate::policy::FsPolicy::default()),
            Arc::new(Env::ambient()),
            Arc::new(WorkingDirectory::Ambient),
        );
        let watcher = Resource::new(crate::filesystem::watch::create().unwrap());
        let mut job = Job::inotify_add_watch(Arc::new(watcher), file.path().into(), false);

        assert_eq!(job.run(&filesystem), Err(AsyncHostError::PermissionDenied));
    }

    #[test]
    fn fixed_cwd_preserves_policy_denial_errors() {
        use crate::policy;
        use crate::runtime::{Env, WorkingDirectory};
        use std::sync::Arc;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("denied.txt");
        std::fs::write(&path, []).unwrap();
        for cwd in [
            WorkingDirectory::Ambient,
            WorkingDirectory::Fixed(directory.path().to_owned()),
        ] {
            let (policy, _) = policy::load_json(b"{}", &crate::runtime::Env::ambient()).unwrap();
            let filesystem = HostFs::with_policy(
                Some(policy.filesystem()),
                Arc::new(Env::ambient()),
                Arc::new(cwd),
            );
            let path = path.clone().into_os_string();
            for mut job in [
                Job::access(path.clone(), 0),
                Job::file_kind_by_path(None, path.clone(), true),
                Job::file_kind_by_path(None, path, false),
            ] {
                assert_eq!(job.run(&filesystem), Err(AsyncHostError::PermissionDenied));
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn removed_directory_cannot_borrow_replacement_path_authority() {
        use crate::runtime::{Env, WorkingDirectory};
        use std::os::fd::IntoRawFd;
        use std::sync::Arc;

        let root = tempfile::tempdir().unwrap();
        let allowed = root.path().join("allowed");
        let held = root.path().join("denied/held");
        std::fs::create_dir_all(allowed.join("anchor")).unwrap();
        std::fs::create_dir_all(&held).unwrap();
        std::fs::write(allowed.join("secret"), b"allowed").unwrap();
        std::fs::write(root.path().join("denied/secret"), b"DENIED").unwrap();
        let environment = Arc::new(Env::ambient());
        let config = serde_json::json!({"fs": {"read": [&allowed, &held], "write": [&held]}});
        let (policy, _) =
            crate::policy::load_json(&serde_json::to_vec(&config).unwrap(), &environment).unwrap();
        let filesystem = HostFs::with_policy(
            Some(policy.filesystem()),
            environment,
            Arc::new(WorkingDirectory::Ambient),
        );
        let parent = Arc::new(Resource::new(
            std::fs::File::open(&held).unwrap().into_raw_fd(),
        ));
        let mut open =
            Job::open(Some(parent), "../secret".into(), 0, 0, false, 0, 0, 0, 8).unwrap();
        assert_eq!(open.run(&filesystem), Err(AsyncHostError::PermissionDenied));

        filesystem.remove_directory_all(&held).unwrap();
        let mut replace = Job::symlink(
            allowed.join("anchor").into_os_string(),
            held.into_os_string(),
            false,
        );
        replace.run(&filesystem).unwrap();

        assert_eq!(open.run(&filesystem), Err(AsyncHostError::PermissionDenied));
    }

    #[test]
    fn relative_job_authority_tracks_the_directory_after_rename() {
        use crate::runtime::{Env, WorkingDirectory};
        use std::sync::Arc;

        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("original");
        let moved = root.path().join("moved");
        std::fs::create_dir(&original).unwrap();
        std::fs::write(original.join("file"), b"keep").unwrap();
        let environment = Arc::new(Env::ambient());
        let config = serde_json::json!({"fs": {"read": [&original], "write": [&original]}});
        let (policy, _) =
            crate::policy::load_json(&serde_json::to_vec(&config).unwrap(), &environment).unwrap();
        let filesystem = HostFs::with_policy(
            Some(policy.filesystem()),
            environment,
            Arc::new(WorkingDirectory::Fixed(root.path().to_owned())),
        );
        let mut open = Job::open_legacy(original.clone().into_os_string(), 3, 0, false, 0, 0);
        open.run(&filesystem).unwrap();
        let Kind::Open {
            result: Some(result),
            ..
        } = open.kind
        else {
            panic!("open result")
        };
        let ResourcePublication::Unpublished(parent) = result.resource else {
            panic!("unpublished resource")
        };
        let parent = Arc::new(parent);
        let mut jobs = [
            Job::open(
                Some(Arc::clone(&parent)),
                "file".into(),
                0,
                0,
                false,
                0,
                0,
                0,
                8,
            )
            .unwrap(),
            Job::remove_at(Some(Arc::clone(&parent)), "file".into()),
            Job::file_kind_by_path(Some(Arc::clone(&parent)), "file".into(), true),
        ];
        // Execute a baseline lookup; keep the mutation Jobs unexecuted until
        // after the move so denial must protect both the moved and new trees.
        Job::file_kind_by_path(Some(Arc::clone(&parent)), "file".into(), true)
            .run(&filesystem)
            .unwrap();
        std::fs::rename(&original, &moved).unwrap();
        std::fs::create_dir(&original).unwrap();
        std::fs::write(original.join("file"), b"replacement").unwrap();
        for job in &mut jobs {
            assert_eq!(job.run(&filesystem), Err(AsyncHostError::PermissionDenied));
        }
        assert_eq!(std::fs::read(moved.join("file")).unwrap(), b"keep");
        assert_eq!(
            std::fs::read(original.join("file")).unwrap(),
            b"replacement"
        );
    }

    #[test]
    fn empty_rmdir_job_does_not_delete_the_execution_directory() {
        use crate::runtime::{Env, WorkingDirectory};
        use std::sync::Arc;

        let directory = tempfile::tempdir().unwrap();
        let filesystem = HostFs::with_policy(
            None,
            Arc::new(Env::ambient()),
            Arc::new(WorkingDirectory::Fixed(directory.path().to_owned())),
        );
        let mut job = Job::rmdir(OsString::new());
        let result = job.run(&filesystem);
        assert!(directory.path().is_dir());
        assert!(result.is_err());
    }

    #[test]
    fn job_executors_reference_native_worker_symbols() {
        for symbol in ported_symbols() {
            symbol.assert_source_exists();
        }
    }

    #[test]
    fn read_job_carries_resource_and_length_payload() {
        let file = std::sync::Arc::new(Resource::invalid());
        let job = Job::read(std::sync::Arc::clone(&file), 8, -1);

        match &job.kind {
            Kind::Read {
                file: Some(actual_file),
                len,
                position,
                result: None,
            } => {
                assert!(std::sync::Arc::ptr_eq(actual_file, &file));
                assert_eq!(*len, 8);
                assert_eq!(*position, -1);
            }
            other => panic!("unexpected payload: {other:?}"),
        }
    }

    #[test]
    fn positioned_write_job_preserves_the_next_sequential_offset() {
        use crate::filesystem::FileGrant;
        use std::sync::Arc;

        let filesystem = HostFs::default();
        let output = tempfile::NamedTempFile::new().unwrap();
        let file = Arc::new(Resource::from_file(
            output.as_file().try_clone().unwrap(),
            FileGrant::UNTRACKED,
        ));
        let mut first = Job::write(Arc::clone(&file), b"abc".to_vec(), -1);
        let mut overwrite = Job::write(Arc::clone(&file), b"X".to_vec(), 1);
        let mut last = Job::write(file, b"de".to_vec(), -1);

        assert_eq!(first.run(&filesystem), Ok(3));
        assert_eq!(overwrite.run(&filesystem), Ok(1));
        assert_eq!(last.run(&filesystem), Ok(2));
        assert_eq!(std::fs::read(output.path()).unwrap(), b"aXcde");
    }

    #[cfg(unix)]
    #[test]
    fn short_write_reports_the_bytes_delivered_and_releases_the_pipe() {
        use crate::filesystem::{FileGrant, pipe};
        use std::io::Read;
        use std::sync::Arc;

        // Oversize a single nonblocking write without assuming a particular pipe capacity.
        let [mut reader, writer] = pipe(true, true).unwrap();
        let file = Resource::from_file(writer, FileGrant::UNTRACKED);
        let len = 2 * 1024 * 1024;
        let mut job = Job::write(Arc::new(file), vec![b'x'; len], -1);
        let written = job.run(&HostFs::default()).unwrap() as usize;

        assert!((1..len).contains(&written));
        let mut bytes = Vec::new();
        // EOF must be observable while the completed Job is still alive.
        reader.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, vec![b'x'; written]);
    }

    #[test]
    fn open_job_carries_owned_path_and_open_flags() {
        let job = Job::open_legacy(OsString::from("/tmp/example"), 2, 3, true, 1, 0o644);

        match &job.kind {
            Kind::Open {
                parent: None,
                filename,
                access,
                create_mode,
                append,
                sync,
                mode,
                request,
                result: None,
            } => {
                assert_eq!(filename, &OsString::from("/tmp/example"));
                assert_eq!(*access, 2);
                assert_eq!(*create_mode, 3);
                assert!(*append);
                assert_eq!(*sync, 1);
                assert_eq!(*mode, 0o644);
                assert_eq!(*request, StatRequest::open_identity());
            }
            other => panic!("unexpected payload: {other:?}"),
        }
    }

    #[test]
    fn realpath_job_carries_owned_path() {
        let job = Job::realpath(OsString::from("/tmp/example"));

        match &job.kind {
            Kind::Realpath { path, result: None } => {
                assert_eq!(path, &OsString::from("/tmp/example"));
            }
            other => panic!("unexpected payload: {other:?}"),
        }
    }

    #[test]
    fn realpath_job_resolves_to_nul_terminated_c_buffer() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target-目录-🦀");
        let link = tmp.path().join("link");
        std::fs::create_dir(&target).unwrap();
        // Windows uses a junction here, which needs no symlink privilege.
        super::super::os::symlink::create(target.as_os_str(), link.as_os_str(), false).unwrap();

        let mut job = Job::realpath(link.into_os_string());

        assert_eq!(job.run(&HostFs::default()), Ok(0));
        let Kind::Realpath {
            result: Some(RealpathJobResult::Unpublished(buffer)),
            ..
        } = &job.kind
        else {
            panic!("expected completed realpath Job");
        };
        #[cfg(unix)]
        let realpath = {
            use std::os::unix::ffi::OsStrExt;
            let bytes = std::ffi::CStr::from_bytes_with_nul(buffer.as_ref()).unwrap();
            OsStr::from_bytes(bytes.to_bytes()).to_owned()
        };
        #[cfg(windows)]
        let realpath = {
            use std::os::windows::ffi::OsStringExt;
            let chunks = buffer.chunks_exact(2);
            assert!(chunks.remainder().is_empty());
            let units = chunks
                .map(|bytes| u16::from_ne_bytes([bytes[0], bytes[1]]))
                .collect::<Vec<_>>();
            assert_eq!(units.last(), Some(&0));
            OsString::from_wide(&units[..units.len() - 1])
        };
        let expected = std::fs::canonicalize(target).unwrap();
        assert_eq!(
            dunce::simplified(std::path::Path::new(&realpath)),
            dunce::simplified(&expected),
        );
    }

    #[test]
    fn realpath_result_is_published_once() {
        let mut job = Job::realpath(OsString::from("unused"));
        let Kind::Realpath { result, .. } = &mut job.kind else {
            unreachable!();
        };
        *result = Some(RealpathJobResult::Unpublished(
            b"resolved\0".to_vec().into_boxed_slice(),
        ));

        let handle = job
            .publish_realpath_result(|buffer| {
                assert_eq!(&*buffer, b"resolved\0");
                42
            })
            .unwrap();
        let same_handle = job
            .publish_realpath_result(|_| {
                panic!("a published realpath result must not be published again")
            })
            .unwrap();

        assert_eq!(handle, 42);
        assert_eq!(same_handle, handle);
    }

    #[test]
    fn resource_job_releases_file_when_worker_finishes() {
        let file = std::sync::Arc::new(Resource::invalid());
        let file_ref = std::sync::Arc::downgrade(&file);
        let mut job = Job::flock(std::sync::Arc::clone(&file), true);
        drop(file);

        let _ = job.run(&HostFs::default());

        assert!(file_ref.upgrade().is_none());
    }
}
