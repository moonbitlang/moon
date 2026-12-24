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

use crate::async_host::{AsyncHostError, AsyncHostResult};
use crate::filesystem::Job as FilesystemJob;
use crate::guest_memory::GuestMemory;
use crate::process::{Job as ProcessJob, SpawnOptions};
use crate::resource::{ResourceClass, ResourceRef};
use crate::thread_pool;

use super::context::ImportContext;
use super::os_string::read_guest as read_guest_os_string;
use super::provenance::ported_imports;

fn filesystem_job_or_failed(job: AsyncHostResult<FilesystemJob>) -> thread_pool::Job {
    job.map(Into::into)
        .unwrap_or_else(|error| thread_pool::make_failed_job(error.errno()))
}

ported_imports! {
pub(super) fn free_job(context: &mut ImportContext<'_>, job: u64) -> AsyncHostResult<()> {
    context.host.free_job(job)
}

#[ported(runtime = "thread_pool.c")]
pub(super) fn job_get_ret(context: &mut ImportContext<'_>, job: u64) -> AsyncHostResult<i32> {
    context.host.with_job_mut(job, |job| {
        if job.err() == 0 && let Ok(process) = job.process_mut() {
            process.consume_wait_result();
        }
        thread_pool::job_get_ret(job) as i32
    })
}

#[ported(runtime = "thread_pool.c")]
pub(super) fn job_get_err(context: &mut ImportContext<'_>, job: u64) -> AsyncHostResult<i32> {
    context.host.with_job(job, thread_pool::job_get_err)
}

pub(super) fn run_job(context: &mut ImportContext<'_>, job: u64) -> AsyncHostResult<()> {
    let cancellation = context.host.with_job(job, |job| job.cancellation_override())?;
    let _wait = if let Some(cancellation) = cancellation {
        context.termination_request.bind_host_wake(|| Ok::<_, AsyncHostError>(move || {
            let _ = cancellation.cancel();
        }))?
    } else {
        None
    };
    context.host.run_job(job)
}

pub(super) fn init_thread_pool(context: &mut ImportContext<'_>, poll: u64) -> AsyncHostResult<u64> {
    context.host.init_thread_pool(poll)
}

pub(super) fn destroy_thread_pool(context: &mut ImportContext<'_>) {
    context.host.destroy_thread_pool();
}

#[ported(runtime = "thread_pool.c")]
pub(super) fn spawn_worker(
    context: &mut ImportContext<'_>,
    completion_id: i32,
    job: u64,
) -> AsyncHostResult<u64> {
    context.host.spawn_worker(completion_id, job)
}

pub(super) fn spawn_worker_with_pipe(
    context: &mut ImportContext<'_>,
    completion_id: i32,
    job: u64,
    writer: u64,
) -> AsyncHostResult<u64> {
    context.host.spawn_worker_with_pipe(completion_id, job, writer)
}

#[ported(runtime = "thread_pool.c")]
pub(super) fn free_worker(context: &mut ImportContext<'_>, worker: u64) -> AsyncHostResult<()> {
    context.host.free_worker(worker)
}

#[ported(runtime = "thread_pool.c")]
pub(super) fn wake_worker(
    context: &mut ImportContext<'_>,
    worker: u64,
    completion_id: i32,
    job: u64,
) -> AsyncHostResult<()> {
    context.host.wake_worker(worker, completion_id, job)
}

#[ported(runtime = "thread_pool.c")]
pub(super) fn worker_enter_idle(context: &mut ImportContext<'_>, worker: u64) -> AsyncHostResult<()> {
    context.host.worker_enter_idle(worker)
}

#[compat(
    source = "src/internal/event_loop/thread_pool.wasm.mbt",
    original = "thread_pool/cancel_worker",
    upstream_pr = 595,
    replacement = "thread_pool/cancel_worker_with_retry",
    api_only = true
)]
pub(super) fn cancel_worker(context: &mut ImportContext<'_>, worker: u64) -> AsyncHostResult<i32> {
    context.host.cancel_worker(worker)
}

#[ported(runtime = "thread_pool.c", original = "moonbit_rt_cancel_worker")]
pub(super) fn cancel_worker_with_retry(context: &mut ImportContext<'_>, worker: u64) -> AsyncHostResult<i32> {
    context.host.cancel_worker_with_retry(worker)
}

#[ported(runtime = "thread_pool.c")]
#[cfg(unix)]
pub(super) fn fetch_completion(
    context: &mut ImportContext<'_>,
    source_fd: u64,
    dst: u32,
    max_jobs: u32,
) -> i32 {
    match context.with_host_and_memory_mut(|host, memory| {
        host.fetch_completion(memory, source_fd, dst, max_jobs)
    })
    {
        Ok(bytes) => bytes,
        Err(error) => {
            context.host.record_error(error);
            -1
        }
    }
}

#[ported(runtime = "thread_pool.c")]
pub(super) fn make_sleep_job(
    context: &mut ImportContext<'_>,
    duration_ms: i32,
) -> AsyncHostResult<u64> {
    context.host
        .insert_job(thread_pool::make_sleep_job(duration_ms))
}

#[compat(
    source = "src/internal/event_loop/thread_pool.c",
    original = "moonbitlang_async_make_open_job",
    upstream_pr = 527,
    replacement = "thread_pool/make_open_stat_job",
    api_only = true
)]
#[allow(clippy::too_many_arguments)]
pub(super) fn make_open_job_legacy(
    context: &mut ImportContext<'_>,
    path_ptr: u32,
    path_len: u32,
    access: i32,
    create_mode: i32,
    append: i32,
    sync: i32,
    mode: i32,
) -> AsyncHostResult<u64> {
    let filename = read_guest_os_string(context, path_ptr, path_len)?;

    context.host.insert_job(
        FilesystemJob::open_legacy(filename, access, create_mode, append != 0, sync, mode),
    )
}

// Unlike the native ABI, the wasm maker does not receive the eventual output
// buffer. The worker produces a Rust-owned PackedStat and the wasm completion
// callback copies it into current Guest Memory through get_stat_result.
#[compat(
    source = "src/internal/event_loop/thread_pool.wasm.mbt",
    original = "thread_pool/make_open_stat_job",
    upstream_pr = 716,
    replacement = "thread_pool/make_openat_job",
    api_only = true
)]
#[allow(clippy::too_many_arguments)]
pub(super) fn make_open_stat_job(
    context: &mut ImportContext<'_>,
    path_ptr: u32,
    path_len: u32,
    access: i32,
    create_mode: i32,
    append: i32,
    sync: i32,
    mode: i32,
    stat_request: i32,
    stat_result_len: u32,
) -> AsyncHostResult<u64> {
    let filename = read_guest_os_string(context, path_ptr, path_len)?;
    context.host.insert_job(filesystem_job_or_failed(FilesystemJob::open(
        None,
        filename,
        access,
        create_mode,
        append != 0,
        sync,
        mode,
        stat_request as u32,
        stat_result_len,
    )))
}

#[ported(source = "src/internal/event_loop/fs.c")]
#[allow(clippy::too_many_arguments)]
pub(super) fn make_openat_job(
    context: &mut ImportContext<'_>,
    parent: u64,
    path_ptr: u32,
    path_len: u32,
    access: i32,
    create_mode: i32,
    append: i32,
    sync: i32,
    mode: i32,
    stat_request: i32,
    stat_result_len: u32,
) -> AsyncHostResult<u64> {
    let parent = if parent == context.host.invalid_fd() {
        None
    } else {
        Some(context.host.acquire_resource_of_class(parent, ResourceClass::File)?)
    };
    let filename = read_guest_os_string(context, path_ptr, path_len)?;
    context.host.insert_job(filesystem_job_or_failed(FilesystemJob::open(
        parent,
        filename,
        access,
        create_mode,
        append != 0,
        sync,
        mode,
        stat_request as u32,
        stat_result_len,
    )))
}

#[ported(
    source = "src/internal/event_loop/fs.c",
    original = "moonbitlang_async_make_fstatx_job"
)]
pub(super) fn make_fstatx_job(
    context: &mut ImportContext<'_>,
    fd: u64,
    stat_request: i32,
    stat_result_len: u32,
) -> AsyncHostResult<u64> {
    let file = context.host.acquire_resource(fd)?;
    context
        .host
        .insert_job(filesystem_job_or_failed(FilesystemJob::fstatx(
            file,
            stat_request as u32,
            stat_result_len,
        )))
}

#[ported(
    source = "src/internal/event_loop/fs.c",
    original = "moonbitlang_async_make_statx_job"
)]
#[allow(clippy::too_many_arguments)]
pub(super) fn make_statx_job(
    context: &mut ImportContext<'_>,
    path_ptr: u32,
    path_len: u32,
    stat_request: i32,
    stat_result_len: u32,
    parent: u64,
    follow_symlink: i32,
) -> AsyncHostResult<u64> {
    let parent = if parent == context.host.invalid_fd() {
        None
    } else {
        Some(
            context
                .host
                .acquire_resource_of_class(parent, ResourceClass::File)?,
        )
    };
    let path = read_guest_os_string(context, path_ptr, path_len)?;
    context
        .host
        .insert_job(filesystem_job_or_failed(FilesystemJob::statx(
            parent,
            path,
            stat_request as u32,
            stat_result_len,
            follow_symlink != 0,
        )))
}

pub(super) fn get_stat_result(
    context: &mut ImportContext<'_>,
    job: u64,
    dst: u32,
    dst_len: u32,
) -> AsyncHostResult<()> {
    context.with_host_and_memory_mut(|host, memory| {
        host.get_stat_result(memory, job, dst, dst_len)
    })
}

#[ported(runtime = "thread_pool.c")]
pub(super) fn make_read_job(
    context: &mut ImportContext<'_>,
    fd: u64,
    len: u32,
    position: i64,
) -> AsyncHostResult<u64> {
    let file = context
        .host
        .acquire_resource_of_class(fd, ResourceClass::File)?;
    context
        .host
        .insert_job(FilesystemJob::read(file, len, position))
}

#[ported(runtime = "thread_pool.c")]
pub(super) fn make_write_job(
    context: &mut ImportContext<'_>,
    fd: u64,
    ptr: u32,
    offset: u32,
    len: u32,
    position: i64,
) -> AsyncHostResult<u64> {
    let file = context
        .host
        .acquire_resource_of_class(fd, ResourceClass::File)?;
    let ptr = ptr.checked_add(offset).ok_or(AsyncHostError::Fault)?;
    let data = context.with_memory_mut(|memory| Ok(memory.read_exact(ptr, len)?.to_vec()))?;

    context
        .host
        .insert_job(FilesystemJob::write(file, data, position))
}

#[ported(runtime = "thread_pool.c")]
pub(super) fn make_read_console_job(
    context: &mut ImportContext<'_>,
    fd: u64,
    len: u32,
) -> AsyncHostResult<u64> {
    len.checked_mul(2).ok_or(AsyncHostError::Fault)?;
    let file = context
        .host
        .acquire_resource_of_class(fd, ResourceClass::File)?;
    context
        .host
        .insert_job(FilesystemJob::read_console(file, len))
}

#[ported(runtime = "thread_pool.c")]
pub(super) fn make_write_console_job(
    context: &mut ImportContext<'_>,
    fd: u64,
    ptr: u32,
    offset: u32,
    len: u32,
) -> AsyncHostResult<u64> {
    let file = context
        .host
        .acquire_resource_of_class(fd, ResourceClass::File)?;
    let offset = offset.checked_mul(2).ok_or(AsyncHostError::Fault)?;
    let ptr = ptr.checked_add(offset).ok_or(AsyncHostError::Fault)?;
    let len = len.checked_mul(2).ok_or(AsyncHostError::Fault)?;
    let data = context.with_memory_mut(|memory| {
        Ok(memory
            .read_exact(ptr, len)?
            .chunks_exact(2)
            .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
            .collect())
    })?;
    context
        .host
        .insert_job(FilesystemJob::write_console(file, data))
}

// Counts are UTF-16 code units, as for `make_read_console_job`. A closed
// terminal passes an invalid Handle; like the native worker's EBADF, that
// fails the Job instead of trapping. So does failing to create the Job's
// cancellation event.
#[ported(runtime = "tty.c")]
pub(super) fn make_read_console_input_job(
    context: &mut ImportContext<'_>,
    input: u64,
    len: u32,
) -> AsyncHostResult<u64> {
    len.checked_mul(2).ok_or(AsyncHostError::Fault)?;
    let job = context
        .host
        .acquire_resource_of_class(input, ResourceClass::File)
        .and_then(|input| FilesystemJob::read_console_input(input, len));
    context.host.insert_job(filesystem_job_or_failed(job))
}

#[ported(runtime = "tty.c")]
/// Whether a resize was read along with the input a console input Job
/// returned.
pub(super) fn read_console_input_job_get_resized(
    context: &mut ImportContext<'_>,
    job: u64,
) -> AsyncHostResult<i32> {
    context
        .host
        .with_job(job, |job| job.filesystem()?.read_console_input_resized())?
        .map(i32::from)
}

pub(super) fn get_read_console_result(
    context: &mut ImportContext<'_>,
    job: u64,
    dst: u32,
    offset: u32,
    len: u32,
) -> AsyncHostResult<()> {
    context.with_host_and_memory_mut(|host, memory| {
        host.get_read_console_result(memory, job, dst, offset, len)
    })
}

pub(super) fn get_read_result(
    context: &mut ImportContext<'_>,
    job: u64,
    dst: u32,
    offset: u32,
    len: u32,
) -> AsyncHostResult<()> {
    context.with_host_and_memory_mut(|host, memory| {
        host.get_read_result(memory, job, dst, offset, len)
    })
}

#[compat(
    source = "src/internal/event_loop/thread_pool.c",
    original = "moonbitlang_async_make_file_kind_by_path_job",
    upstream_pr = 527,
    replacement = "thread_pool/make_statx_job with STAT_FILE_KIND",
    api_only = true
)]
pub(super) fn make_file_kind_by_path_job(
    context: &mut ImportContext<'_>,
    parent: u64,
    path_ptr: u32,
    path_len: u32,
    follow_symlink: i32,
) -> AsyncHostResult<u64> {
    let parent = if parent == context.host.invalid_fd() {
        None
    } else {
        Some(
            context
                .host
                .acquire_resource_of_class(parent, ResourceClass::File)?,
        )
    };
    let path = read_guest_os_string(context, path_ptr, path_len)?;

    context.host.insert_job(
        FilesystemJob::file_kind_by_path(parent, path, follow_symlink != 0),
    )
}

#[compat(
    source = "src/internal/event_loop/thread_pool.c",
    original = "moonbitlang_async_make_file_size_job",
    upstream_pr = 527,
    replacement = "thread_pool/make_fstatx_job with STAT_FILE_SIZE",
    api_only = true
)]
pub(super) fn make_file_size_job(context: &mut ImportContext<'_>, fd: u64) -> AsyncHostResult<u64> {
    let file = context
        .host
        .acquire_resource_of_class(fd, ResourceClass::File)?;
    context.host.insert_job(FilesystemJob::file_size(file))
}

#[compat(
    source = "src/internal/event_loop/thread_pool.c",
    original = "moonbitlang_async_get_file_size_result",
    upstream_pr = 527,
    replacement = "thread_pool/get_stat_result",
    api_only = true
)]
pub(super) fn get_file_size_result(context: &mut ImportContext<'_>, job: u64) -> AsyncHostResult<i64> {
    context.host.get_file_size_result(job)
}

#[compat(
    source = "src/internal/event_loop/thread_pool.c",
    original = "moonbitlang_async_make_file_time_job",
    upstream_pr = 527,
    replacement = "thread_pool/make_fstatx_job with timestamp properties",
    api_only = true
)]
pub(super) fn make_file_time_job(
    context: &mut ImportContext<'_>,
    fd: u64,
) -> AsyncHostResult<u64> {
    let file = context
        .host
        .acquire_resource_of_class(fd, ResourceClass::File)?;
    context.host.insert_job(FilesystemJob::file_time(file))
}

#[compat(
    source = "src/internal/event_loop/thread_pool.c",
    original = "moonbitlang_async_make_file_time_by_path_job",
    upstream_pr = 527,
    replacement = "thread_pool/make_statx_job with timestamp properties",
    api_only = true
)]
pub(super) fn make_file_time_by_path_job(
    context: &mut ImportContext<'_>,
    path_ptr: u32,
    path_len: u32,
    follow_symlink: i32,
) -> AsyncHostResult<u64> {
    let path = read_guest_os_string(context, path_ptr, path_len)?;

    context.host.insert_job(
        FilesystemJob::file_time_by_path(path, follow_symlink != 0),
    )
}

pub(super) fn get_file_time_result(
    context: &mut ImportContext<'_>,
    job: u64,
    out: u32,
) -> AsyncHostResult<()> {
    context.with_host_and_memory_mut(|host, memory| {
        host.get_file_time_result(memory, job, out)
    })
}

#[ported(source = "src/internal/event_loop/fs.c")]
pub(super) fn make_access_job(
    context: &mut ImportContext<'_>,
    path_ptr: u32,
    path_len: u32,
    access: i32,
) -> AsyncHostResult<u64> {
    let path = read_guest_os_string(context, path_ptr, path_len)?;

    context
        .host
        .insert_job(FilesystemJob::access(path, access))
}

#[ported(source = "src/internal/event_loop/fs.c")]
pub(super) fn make_chmod_job(
    context: &mut ImportContext<'_>,
    path_ptr: u32,
    path_len: u32,
    mode: i32,
) -> AsyncHostResult<u64> {
    let path = read_guest_os_string(context, path_ptr, path_len)?;

    context
        .host
        .insert_job(FilesystemJob::chmod(path, mode))
}

#[ported(source = "src/internal/event_loop/fs.c")]
pub(super) fn make_fsync_job(
    context: &mut ImportContext<'_>,
    fd: u64,
    only_data: i32,
) -> AsyncHostResult<u64> {
    let file = context
        .host
        .acquire_resource_of_class(fd, ResourceClass::File)?;
    context
        .host
        .insert_job(FilesystemJob::fsync(file, only_data != 0))
}

#[ported(source = "src/internal/event_loop/fs.c")]
pub(super) fn make_flock_job(
    context: &mut ImportContext<'_>,
    fd: u64,
    exclusive: i32,
) -> AsyncHostResult<u64> {
    let file = context
        .host
        .acquire_resource_of_class(fd, ResourceClass::File)?;
    context
        .host
        .insert_job(FilesystemJob::flock(file, exclusive != 0))
}

#[compat(
    source = "src/internal/event_loop/thread_pool.wasm.mbt",
    original = "thread_pool/make_remove_job",
    upstream_pr = 716,
    replacement = "thread_pool/make_removeat_job",
    api_only = true
)]
pub(super) fn make_remove_job(
    context: &mut ImportContext<'_>,
    path_ptr: u32,
    path_len: u32,
) -> AsyncHostResult<u64> {
    let path = read_guest_os_string(context, path_ptr, path_len)?;
    context.host.insert_job(FilesystemJob::remove(path))
}

#[ported(source = "src/internal/event_loop/fs.c")]
pub(super) fn make_removeat_job(
    context: &mut ImportContext<'_>,
    parent: u64,
    path_ptr: u32,
    path_len: u32,
) -> AsyncHostResult<u64> {
    let parent = if parent == context.host.invalid_fd() {
        None
    } else {
        Some(context.host.acquire_resource_of_class(parent, ResourceClass::File)?)
    };
    let path = read_guest_os_string(context, path_ptr, path_len)?;
    context.host.insert_job(FilesystemJob::remove_at(parent, path))
}

#[ported(source = "src/internal/event_loop/fs.c")]
pub(super) fn make_rename_job(
    context: &mut ImportContext<'_>,
    old_path_ptr: u32,
    old_path_len: u32,
    new_path_ptr: u32,
    new_path_len: u32,
    replace: i32,
) -> AsyncHostResult<u64> {
    let old_path = read_guest_os_string(context, old_path_ptr, old_path_len)?;
    let new_path = read_guest_os_string(context, new_path_ptr, new_path_len)?;

    context
        .host
        .insert_job(FilesystemJob::rename(old_path, new_path, replace != 0))
}

#[ported(source = "src/internal/event_loop/fs.c")]
pub(super) fn make_symlink_job(
    context: &mut ImportContext<'_>,
    target_ptr: u32,
    target_len: u32,
    path_ptr: u32,
    path_len: u32,
    force_symlink: i32,
) -> AsyncHostResult<u64> {
    let target = read_guest_os_string(context, target_ptr, target_len)?;
    let path = read_guest_os_string(context, path_ptr, path_len)?;

    context.host.insert_job(
        FilesystemJob::symlink(target, path, force_symlink != 0),
    )
}

#[ported(source = "src/internal/event_loop/fs.c")]
pub(super) fn make_mkdir_job(
    context: &mut ImportContext<'_>,
    path_ptr: u32,
    path_len: u32,
    mode: i32,
) -> AsyncHostResult<u64> {
    let path = read_guest_os_string(context, path_ptr, path_len)?;

    context
        .host
        .insert_job(FilesystemJob::mkdir(path, mode))
}

#[ported(source = "src/internal/event_loop/fs.c")]
pub(super) fn make_rmdir_job(
    context: &mut ImportContext<'_>,
    path_ptr: u32,
    path_len: u32,
) -> AsyncHostResult<u64> {
    let path = read_guest_os_string(context, path_ptr, path_len)?;
    context.host.insert_job(FilesystemJob::rmdir(path))
}

#[ported(source = "src/internal/event_loop/fs.c")]
pub(super) fn make_readdir_job(
    context: &mut ImportContext<'_>,
    dir: u64,
    buf: u64,
    len: u32,
    restart: i32,
) -> AsyncHostResult<u64> {
    let dir = context
        .host
        .acquire_resource_of_class(dir, ResourceClass::File)?;
    let buffer = context.host.buffers().lease(buf)?;
    context.host.insert_job(
        FilesystemJob::readdir(dir, buffer, len, restart != 0),
    )
}

#[ported(
    source = "src/internal/event_loop/fs.c",
    original = "moonbitlang_async_make_inotify_add_watch_job"
)]
#[cfg(target_os = "linux")]
pub(super) fn make_inotify_add_watch_job(
    context: &mut ImportContext<'_>,
    inotify: u64,
    path_ptr: u32,
    path_len: u32,
    is_dir: i32,
) -> AsyncHostResult<u64> {
    let inotify = context
        .host
        .acquire_resource_of_class(inotify, ResourceClass::File)?;
    let path = read_guest_os_string(context, path_ptr, path_len)?;
    context.host.insert_job(
        FilesystemJob::inotify_add_watch(inotify, path, is_dir != 0),
    )
}

#[ported(runtime = "thread_pool.c")]
pub(super) fn make_bind_job(
    context: &mut ImportContext<'_>,
    socket: u64,
    addr: u32,
    addr_len: u32,
) -> AsyncHostResult<u64> {
    let socket = context.host.acquire_socket_resource(socket)?;
    let addr = context.with_memory_mut(|memory| Ok(memory.read_exact(addr, addr_len)?.to_vec()))?;
    context.host.make_bind_job(socket, addr)
}

#[ported(runtime = "thread_pool.c")]
pub(super) fn make_getaddrinfo_job(
    context: &mut ImportContext<'_>,
    host: u32,
    host_len: u32,
) -> AsyncHostResult<u64> {
    let host = read_guest_os_string(context, host, host_len)?;
    context.host.make_getaddrinfo_job(host)
}

#[compat(
    source = "src/internal/event_loop/thread_pool.wasm.mbt",
    original = "thread_pool/make_spawn_job/unix",
    upstream_pr = 546,
    replacement = "thread_pool/spawn_job/unix + thread_pool/spawn_job/set_cwd",
    api_only = true
)]
#[cfg(unix)]
#[allow(clippy::too_many_arguments)]
pub(super) fn make_spawn_job_unix(
    context: &mut ImportContext<'_>,
    path: u32,
    path_len: u32,
    args: u64,
    env: u64,
    inherited_env_entry_count: u32,
    stdin: u64,
    stdout: u64,
    stderr: u64,
    cwd: u32,
    cwd_len: u32,
    has_cwd: i32,
) -> AsyncHostResult<u64> {
    let (args, env) = context.host.process_inputs().take_legacy_spawn_inputs(
        args,
        env,
        inherited_env_entry_count,
    )?;
    let path = read_guest_os_string(context, path, path_len)?;
    let cwd = if has_cwd == 0 {
        None
    } else {
        Some(read_guest_os_string(context, cwd, cwd_len)?)
    };
    let stdin = optional_resource(context, stdin)?;
    let stdout = optional_resource(context, stdout)?;
    let stderr = optional_resource(context, stderr)?;
    let options = SpawnOptions {
        child_signal_mask: context.host.thread_pool_child_signal_mask()?,
    };
    context
        .host
        .insert_job(ProcessJob::spawn_unix(
            path, args, env, stdin, stdout, stderr, cwd, options,
        ))
}

#[ported(
    runtime = "thread_pool.c",
    original = "moonbit_rt_make_spawn_job"
)]
#[cfg(unix)]
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_job_unix(
    context: &mut ImportContext<'_>,
    path: u32,
    path_len: u32,
    args: u64,
    env: u64,
    stdin: u64,
    stdout: u64,
    stderr: u64,
) -> AsyncHostResult<u64> {
    let (args, env) = context
        .host.process_inputs()
        .take_spawn_inputs(args, env)?;
    let path = read_guest_os_string(context, path, path_len)?;
    let stdin = optional_resource(context, stdin)?;
    let stdout = optional_resource(context, stdout)?;
    let stderr = optional_resource(context, stderr)?;
    let options = SpawnOptions {
        child_signal_mask: context.host.thread_pool_child_signal_mask()?,
    };
    context
        .host
        .insert_job(ProcessJob::spawn_unix(
            path, args, env, stdin, stdout, stderr, None, options,
        ))
}

#[ported(
    runtime = "thread_pool.c",
    original = "moonbit_rt_spawn_job_set_cwd"
)]
pub(super) fn spawn_job_set_cwd(
    context: &mut ImportContext<'_>,
    job: u64,
    cwd: u32,
    cwd_len: u32,
) -> AsyncHostResult<()> {
    let cwd = read_guest_os_string(context, cwd, cwd_len)?;
    context.host.spawn_job_set_cwd(job, cwd)
}

#[compat(
    source = "src/internal/event_loop/thread_pool.wasm.mbt",
    original = "thread_pool/make_spawn_job/windows",
    upstream_pr = 546,
    replacement = "thread_pool/spawn_job/windows + spawn-job setters",
    api_only = true
)]
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(super) fn make_spawn_job_windows(
    context: &mut ImportContext<'_>,
    command_line: u32,
    command_line_len: u32,
    env: u64,
    stdin: u64,
    stdout: u64,
    stderr: u64,
    cwd: u32,
    cwd_len: u32,
    has_cwd: i32,
    no_console_window: i32,
    is_orphan: i32,
) -> AsyncHostResult<u64> {
    let env = context.host.process_inputs().take_legacy_env(env)?;
    let command_line = read_guest_os_string(context, command_line, command_line_len)?;
    let cwd = if has_cwd == 0 {
        None
    } else {
        Some(read_guest_os_string(context, cwd, cwd_len)?)
    };
    let stdin = optional_resource(context, stdin)?;
    let stdout = optional_resource(context, stdout)?;
    let stderr = optional_resource(context, stderr)?;
    let options = SpawnOptions {
        no_console_window: no_console_window != 0,
        is_orphan: is_orphan != 0,
    };
    context
        .host
        .insert_job(ProcessJob::spawn_windows(
            command_line,
            env,
            stdin,
            stdout,
            stderr,
            cwd,
            options,
        ))
}

#[ported(
    runtime = "thread_pool.c",
    original = "moonbit_rt_make_spawn_job"
)]
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_job_windows(
    context: &mut ImportContext<'_>,
    command_line: u32,
    command_line_len: u32,
    env: u64,
    stdin: u64,
    stdout: u64,
    stderr: u64,
    is_orphan: i32,
) -> AsyncHostResult<u64> {
    let env = context.host.process_inputs().take_env(env)?;
    let command_line = read_guest_os_string(context, command_line, command_line_len)?;
    let stdin = optional_resource(context, stdin)?;
    let stdout = optional_resource(context, stdout)?;
    let stderr = optional_resource(context, stderr)?;
    let options = SpawnOptions {
        no_console_window: false,
        is_orphan: is_orphan != 0,
    };
    context
        .host
        .insert_job(ProcessJob::spawn_windows(
            command_line,
            env,
            stdin,
            stdout,
            stderr,
            None,
            options,
        ))
}

#[ported(
    runtime = "thread_pool.c",
    original = "moonbit_rt_spawn_job_set_no_console_window"
)]
#[cfg(windows)]
pub(super) fn spawn_job_set_no_console_window(
    context: &mut ImportContext<'_>,
    job: u64,
) -> AsyncHostResult<()> {
    context.host.spawn_job_set_no_console_window(job)
}

#[ported(
    runtime = "thread_pool.c",
    original = "moonbit_rt_get_spawn_job_result_handle"
)]
pub(super) fn spawn_job_get_result_handle(
    context: &mut ImportContext<'_>,
    job: u64,
) -> AsyncHostResult<u64> {
    context.host.get_spawn_job_result_handle(job)
}

// The legacy wasm wrapper passes SpawnJob by value. Its nested Job is a
// two-field valtype, so MoonBit lowers both the JobHandle and its optional
// copy-output closure into this import. Spawn jobs never install that closure;
// validate the representation invariant while this guest ABI remains in use.
pub(super) fn get_spawn_job_result_handle_legacy(
    context: &mut ImportContext<'_>,
    job: u64,
    copy_output: i32,
) -> AsyncHostResult<u64> {
    if copy_output != 0 {
        return Err(AsyncHostError::Inval);
    }
    spawn_job_get_result_handle(context, job)
}

#[ported(runtime = "thread_pool.c")]
pub(super) fn make_wait_for_process_job(
    context: &mut ImportContext<'_>,
    handle: u64,
    pid: i32,
) -> AsyncHostResult<u64> {
    context.host.make_wait_for_process_job(handle, pid)
}

#[compat(
    source = "src/internal/event_loop/thread_pool.c",
    original = "moonbitlang_async_make_sigwait_job",
    upstream_pr = 581,
    replacement = "signal/start_signal_handler and signal/terminate_signal_handler",
    api_only = true
)]
#[cfg(unix)]
pub(super) fn make_sigwait_job(
    context: &mut ImportContext<'_>,
    signals: u32,
    signals_len: u32,
) -> AsyncHostResult<u64> {
    let signals =
        context.with_memory_mut(|memory| read_i32_array(memory, signals, signals_len))?;
    context.host.make_sigwait_job(signals)
}

fn optional_resource(
    context: &mut ImportContext<'_>,
    handle: u64,
) -> AsyncHostResult<Option<ResourceRef>> {
    if handle == context.host.invalid_fd() {
        Ok(None)
    } else {
        context.host.acquire_resource(handle).map(Some)
    }
}

pub(super) fn get_getaddrinfo_result(
    context: &mut ImportContext<'_>,
    job: u64,
) -> AsyncHostResult<u64> {
    context.host.get_getaddrinfo_result(job)
}

#[cfg(unix)]
fn read_i32_array(
    memory: &(impl GuestMemory + ?Sized),
    offset: u32,
    len: u32,
) -> AsyncHostResult<Vec<i32>> {
    let len = usize::try_from(len).map_err(|_| AsyncHostError::Fault)?;
    let byte_len = len
        .checked_mul(std::mem::size_of::<i32>())
        .ok_or(AsyncHostError::Fault)?;
    let bytes = memory.read_exact(
        offset,
        u32::try_from(byte_len).map_err(|_| AsyncHostError::Fault)?,
    )?;
    Ok(bytes
        .chunks_exact(std::mem::size_of::<i32>())
        .map(|chunk| i32::from_le_bytes(chunk.try_into().unwrap()))
        .collect())
}

#[ported(source = "src/internal/event_loop/fs.c")]
pub(super) fn make_realpath_job(
    context: &mut ImportContext<'_>,
    path_ptr: u32,
    path_len: u32,
) -> AsyncHostResult<u64> {
    let path = read_guest_os_string(context, path_ptr, path_len)?;
    context
        .host
        .insert_job(FilesystemJob::realpath(path))
}

#[ported(source = "src/internal/event_loop/fs.c")]
pub(super) fn get_realpath_result(
    context: &mut ImportContext<'_>,
    job: u64,
) -> AsyncHostResult<u64> {
    context.host.get_realpath_result(job)
}

#[ported(source = "src/internal/event_loop/fs.c")]
pub(super) fn open_job_get_fd(context: &mut ImportContext<'_>, job: u64) -> AsyncHostResult<u64> {
    context.host.open_job_get_fd(job)
}

#[compat(
    source = "src/internal/event_loop/thread_pool.c",
    original = "moonbitlang_async_open_job_get_kind",
    upstream_pr = 527,
    replacement = "thread_pool/get_stat_result with STAT_FILE_KIND",
    api_only = true
)]
pub(super) fn open_job_get_kind(context: &mut ImportContext<'_>, job: u64) -> AsyncHostResult<i32> {
    context.host.open_job_get_kind(job)
}

#[compat(
    source = "src/internal/event_loop/thread_pool.c",
    original = "moonbitlang_async_open_job_get_dev_id",
    upstream_pr = 527,
    replacement = "thread_pool/get_stat_result with STAT_DEVICE_ID",
    api_only = true
)]
pub(super) fn open_job_get_dev_id(context: &mut ImportContext<'_>, job: u64) -> AsyncHostResult<u64> {
    context.host.open_job_get_dev_id(job)
}

#[compat(
    source = "src/internal/event_loop/thread_pool.c",
    original = "moonbitlang_async_open_job_get_file_id",
    upstream_pr = 527,
    replacement = "thread_pool/get_stat_result with STAT_FILE_ID",
    api_only = true
)]
pub(super) fn open_job_get_file_id(context: &mut ImportContext<'_>, job: u64) -> AsyncHostResult<u64> {
    context.host.open_job_get_file_id(job)
}

}
