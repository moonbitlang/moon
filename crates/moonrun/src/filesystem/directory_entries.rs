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

//! Checked interpretation of native directory records returned by filesystem Jobs.
//! Offsets address a host-owned result buffer, independently of Guest Memory.

use crate::async_host::{AsyncHostError, AsyncHostResult};
use crate::upstream::ported_fns;

// Each platform owns the layout of its native records. Build the standalone
// Linux decoder on other test hosts as well for malformed-record coverage.
#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
use windows as platform;

ported_fns! {
    #[ported(
        source = "src/fs/dir.c",
        original = "moonbitlang_async_dir_buffer_min_size"
    )]
    pub(crate) fn buffer_min_size() -> u32 {
        u32::try_from(platform::BUFFER_MIN_SIZE).expect("directory buffer size fits u32")
    }

    #[ported(
        source = "src/fs/dir.c",
        original = "moonbitlang_async_dir_entry_length"
    )]
    pub(crate) fn entry_length(buf: &[u8], offset: u32) -> AsyncHostResult<u32> {
        platform::entry_length(buf, offset).ok_or(AsyncHostError::Fault)
    }

    #[ported(
        source = "src/fs/dir.c",
        original = "moonbitlang_async_dir_entry_get_name_len"
    )]
    pub(crate) fn entry_name_len(buf: &[u8], offset: u32) -> AsyncHostResult<u32> {
        platform::entry_name_len(buf, offset).ok_or(AsyncHostError::Fault)
    }

    #[ported(
        source = "src/fs/dir.c",
        original = "moonbitlang_async_dir_entry_get_name_offset"
    )]
    pub(crate) fn entry_name_offset(
        buf: &[u8],
        offset: u32,
    ) -> AsyncHostResult<u32> {
        platform::entry_name_offset(buf, offset).ok_or(AsyncHostError::Fault)
    }

    #[ported(
        source = "src/fs/dir.c",
        original = "moonbitlang_async_dir_entry_is_dir"
    )]
    pub(crate) fn entry_is_dir(buf: &[u8], offset: u32) -> AsyncHostResult<i32> {
        platform::entry_is_dir(buf, offset).ok_or(AsyncHostError::Fault)
    }

    #[ported(
        source = "src/fs/dir.c",
        original = "moonbitlang_async_dir_entry_is_hidden"
    )]
    pub(crate) fn entry_is_hidden(buf: &[u8], offset: u32) -> AsyncHostResult<bool> {
        platform::entry_is_hidden(buf, offset).ok_or(AsyncHostError::Fault)
    }

    #[ported(
        source = "src/fs/dir.c",
        original = "moonbitlang_async_dir_entry_get_file_id"
    )]
    pub(crate) fn entry_file_id(buf: &[u8], offset: u32) -> AsyncHostResult<u64> {
        platform::entry_file_id(buf, offset).ok_or(AsyncHostError::Fault)
    }
}

/// Collect names and removal kinds from the open directory.
#[cfg(unix)]
pub(super) fn children(file: &std::fs::File) -> std::io::Result<Vec<(std::ffi::OsString, bool)>> {
    use std::{ffi::OsStr, io::ErrorKind, os::unix::ffi::OsStrExt};

    let handle = super::os::raw_file(file);
    let mut buffer = vec![0; 16 * 1024];
    let mut children = Vec::new();
    loop {
        let mut remaining = super::os::directory::read(handle, &mut buffer, false)?;
        if remaining == 0 {
            return Ok(children);
        }

        let mut records = buffer.as_slice();
        while remaining > 0 {
            let len = entry_length(records, 0).map_err(|_| ErrorKind::InvalidData)? as usize;
            let (record, rest) = records
                .split_at_checked(len)
                .filter(|(record, _)| !record.is_empty())
                .ok_or(ErrorKind::InvalidData)?;
            records = rest;
            // getattrlistbulk counts records; getdents64 counts bytes.
            let consumed = if cfg!(target_os = "macos") { 1 } else { len };
            remaining = remaining
                .checked_sub(consumed)
                .ok_or(ErrorKind::InvalidData)?;

            let name =
                OsStr::from_bytes(platform::entry_name(record, 0).ok_or(ErrorKind::InvalidData)?);
            if name == "." || name == ".." {
                continue;
            }
            let is_directory = match entry_is_dir(record, 0).map_err(|_| ErrorKind::InvalidData)? {
                -1 => match super::os::metadata::file_info_at(Some(handle), name, false) {
                    Ok(stat) => stat.st_mode & libc::S_IFMT == libc::S_IFDIR,
                    Err(error) if error.kind() == ErrorKind::NotFound => continue,
                    Err(error) => return Err(error),
                },
                kind => kind != 0,
            };
            children.push((name.to_owned(), is_directory));
        }
    }
}

#[cfg(windows)]
pub(super) use windows::children;
