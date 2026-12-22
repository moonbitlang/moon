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

//! Checked accessors for Windows FILE_ID_BOTH_DIR_INFO records.

use windows_sys::Win32::Foundation::MAX_PATH;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_ID_BOTH_DIR_INFO,
};

const NAME_OFFSET: usize = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);

pub(super) const BUFFER_MIN_SIZE: usize =
    size_of::<FILE_ID_BOTH_DIR_INFO>() + MAX_PATH as usize * size_of::<u16>();

pub(super) fn entry_length(buf: &[u8], offset: u32) -> Option<u32> {
    Some(entry(buf, offset)?.NextEntryOffset)
}

pub(super) fn entry_name_len(buf: &[u8], offset: u32) -> Option<u32> {
    Some(entry(buf, offset)?.FileNameLength)
}

pub(super) fn entry_name_offset(buf: &[u8], offset: u32) -> Option<u32> {
    name_range(buf, offset)?;
    u32::try_from(NAME_OFFSET).ok()
}

pub(super) fn entry_is_dir(buf: &[u8], offset: u32) -> Option<i32> {
    let attributes = entry(buf, offset)?.FileAttributes;
    Some(i32::from(
        (attributes & FILE_ATTRIBUTE_REPARSE_POINT) == 0
            && (attributes & FILE_ATTRIBUTE_DIRECTORY) != 0,
    ))
}

pub(super) fn entry_is_hidden(buf: &[u8], offset: u32) -> Option<bool> {
    Some((entry(buf, offset)?.FileAttributes & FILE_ATTRIBUTE_HIDDEN) != 0)
}

pub(super) fn entry_file_id(buf: &[u8], offset: u32) -> Option<u64> {
    Some(entry(buf, offset)?.FileId as u64)
}

fn entry(buf: &[u8], offset: u32) -> Option<FILE_ID_BOTH_DIR_INFO> {
    let start = usize::try_from(offset).ok()?;
    let end = start.checked_add(size_of::<FILE_ID_BOTH_DIR_INFO>())?;
    let header = buf.get(start..end)?;
    // SAFETY: The slice covers the whole header, whose fields admit every
    // bit pattern. The record may start at an unaligned address.
    Some(unsafe { std::ptr::read_unaligned(header.as_ptr().cast()) })
}

fn name_range(buf: &[u8], offset: u32) -> Option<(usize, usize)> {
    let entry = entry(buf, offset)?;
    let entry_start = usize::try_from(offset).ok()?;
    let name_start = entry_start.checked_add(NAME_OFFSET)?;
    let name_len = usize::try_from(entry.FileNameLength).ok()?;
    let name_end = name_start.checked_add(name_len)?;
    if name_end > buf.len() {
        return None;
    }
    Some((name_start, name_len))
}

/// Windows directory junctions use rmdir even though their contents must never be visited.
pub(in crate::filesystem) fn children(
    file: &std::fs::File,
) -> std::io::Result<Vec<(std::ffi::OsString, bool)>> {
    use crate::filesystem::os;
    use std::{ffi::OsString, io, os::windows::ffi::OsStringExt};

    let handle = os::raw_file(file);
    let mut buffer = vec![0; 16 * 1024];
    let mut children = Vec::new();
    while os::directory::read(handle, &mut buffer, false)? != 0 {
        let mut offset = 0;
        loop {
            let entry = entry(&buffer, offset).ok_or(io::ErrorKind::InvalidData)?;
            let (start, len) = name_range(&buffer, offset).ok_or(io::ErrorKind::InvalidData)?;
            let name: Vec<_> = buffer[start..start + len]
                .chunks_exact(2)
                .map(|unit| u16::from_ne_bytes([unit[0], unit[1]]))
                .collect();
            let name = OsString::from_wide(&name);
            if name != "." && name != ".." {
                children.push((name, entry.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0));
            }
            if entry.NextEntryOffset == 0 {
                break;
            }
            offset = offset
                .checked_add(entry.NextEntryOffset)
                .ok_or(io::ErrorKind::InvalidData)?;
        }
    }
    Ok(children)
}

#[cfg(test)]
mod tests {
    use super::super as abi;
    use super::*;
    use crate::async_host::AsyncHostError;
    use std::mem::offset_of;

    #[test]
    fn final_junction_has_a_utf16_name_and_is_not_traversable() {
        const OFFSET: usize = 1;
        const ATTRS: usize = offset_of!(FILE_ID_BOTH_DIR_INFO, FileAttributes);
        const LEN: usize = offset_of!(FILE_ID_BOTH_DIR_INFO, FileNameLength);
        const ID: usize = offset_of!(FILE_ID_BOTH_DIR_INFO, FileId);
        let mut buf = [0; OFFSET + size_of::<FILE_ID_BOTH_DIR_INFO>()];
        let record = &mut buf[OFFSET..];
        let attrs = FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_REPARSE_POINT;
        record[ATTRS..ATTRS + 4].copy_from_slice(&attrs.to_ne_bytes());
        record[LEN..LEN + 4].copy_from_slice(&2_u32.to_ne_bytes());
        record[ID..ID + 8].copy_from_slice(&42_u64.to_ne_bytes());
        record[NAME_OFFSET..NAME_OFFSET + 2].copy_from_slice(&0x4e2d_u16.to_ne_bytes());

        let offset = OFFSET as u32;
        assert_eq!(abi::entry_length(&buf, offset), Ok(0));
        assert_eq!(abi::entry_name_len(&buf, offset), Ok(2));
        assert_eq!(abi::entry_name_offset(&buf, offset), Ok(NAME_OFFSET as u32));
        assert_eq!(abi::entry_is_dir(&buf, offset), Ok(0));
        assert_eq!(abi::entry_is_hidden(&buf, offset), Ok(true));
        assert_eq!(abi::entry_file_id(&buf, offset), Ok(42));

        // The length field is accessible even when the name extends past the buffer.
        buf[OFFSET + LEN..OFFSET + LEN + 4].copy_from_slice(&u32::MAX.to_ne_bytes());
        assert_eq!(abi::entry_name_len(&buf, offset), Ok(u32::MAX));
        assert_eq!(
            abi::entry_name_offset(&buf, offset),
            Err(AsyncHostError::Fault)
        );
        assert_eq!(
            abi::entry_length(&buf[..buf.len() - 1], offset),
            Err(AsyncHostError::Fault)
        );
    }
}
