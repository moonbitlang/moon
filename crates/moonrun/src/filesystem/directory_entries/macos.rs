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

//! Checked accessors for macOS getattrlistbulk directory records.

const NAME_MAX: usize = 255;
const DIRENT_SIZE: usize = 44;
const RECLEN: usize = 0;
const ATTRS: usize = 4;
const NAME: usize = 24;
const NAME_LENGTH: usize = 28;
const TYPE: usize = 32;
const FILEID: usize = 36;

pub(super) const BUFFER_MIN_SIZE: usize = DIRENT_SIZE + NAME_MAX;

pub(super) fn entry_length(buf: &[u8], offset: u32) -> Option<u32> {
    Some(u32::from_ne_bytes(read_field(buf, offset, RECLEN)?))
}

pub(super) fn entry_name(buf: &[u8], offset: u32) -> Option<&[u8]> {
    let (start, len) = name_range(buf, offset)?;
    buf.get(start..)?.get(..len)
}

pub(super) fn entry_name_len(buf: &[u8], offset: u32) -> Option<u32> {
    let (_, len) = name_range(buf, offset)?;
    u32::try_from(len).ok()
}

pub(super) fn entry_name_offset(buf: &[u8], offset: u32) -> Option<u32> {
    u32::try_from(name_offset(buf, offset)?).ok()
}

pub(super) fn entry_is_dir(buf: &[u8], offset: u32) -> Option<i32> {
    let attrs = u32::from_ne_bytes(read_field(buf, offset, ATTRS)?);
    if (attrs & libc::ATTR_CMN_OBJTYPE) == 0 {
        return Some(-1);
    }

    // vnode.h defines VNON = 0 and VDIR = 2. libc does not expose
    // these macOS constants on every supported Rust target.
    match i32::from_ne_bytes(read_field(buf, offset, TYPE)?) {
        0 => Some(-1),
        2 => Some(1),
        _ => Some(0),
    }
}

pub(super) fn entry_is_hidden(buf: &[u8], offset: u32) -> Option<bool> {
    let (start, _) = name_range(buf, offset)?;
    Some(*buf.get(start)? == b'.')
}

pub(super) fn entry_file_id(buf: &[u8], offset: u32) -> Option<u64> {
    Some(u64::from_ne_bytes(read_field(buf, offset, FILEID)?))
}

// The range covers the bytes before the terminator within the declared record.
// Callers reading the name must also check that the bytes are in the buffer.
fn name_range(buf: &[u8], offset: u32) -> Option<(usize, usize)> {
    let entry = usize::try_from(offset).ok()?;
    let record_len = usize::try_from(entry_length(buf, offset)?).ok()?;
    let name_start = entry.checked_add(name_offset(buf, offset)?)?;
    let name_len = u32::from_ne_bytes(read_field(buf, offset, NAME_LENGTH)?);
    let name_len = usize::try_from(name_len).ok()?.checked_sub(1)?;
    let name_end = name_start.checked_add(name_len)?;
    let record_end = entry.checked_add(record_len)?;
    if name_end > record_end {
        return None;
    }
    Some((name_start, name_len))
}

fn name_offset(buf: &[u8], offset: u32) -> Option<usize> {
    // attrreference_t reports the displacement from the reference itself.
    let displacement = i32::from_ne_bytes(read_field(buf, offset, NAME)?);
    NAME.checked_add(usize::try_from(displacement).ok()?)
}

fn read_field<const N: usize>(buf: &[u8], offset: u32, field: usize) -> Option<[u8; N]> {
    let record = buf.get(usize::try_from(offset).ok()?..)?;
    record.get(field..)?.first_chunk().copied()
}

#[cfg(test)]
mod tests {
    use super::super as abi;
    use super::*;

    #[test]
    fn macos_entry_accessors_read_native_getattrlistbulk_layout() {
        let base = 100usize;
        let mut buf = [0; 200];
        buf[base + RECLEN..base + RECLEN + 4].copy_from_slice(&52_u32.to_ne_bytes());
        buf[base + ATTRS..base + ATTRS + 4].copy_from_slice(&libc::ATTR_CMN_OBJTYPE.to_ne_bytes());
        buf[base + NAME..base + NAME + 4].copy_from_slice(&20_i32.to_ne_bytes());
        buf[base + NAME_LENGTH..base + NAME_LENGTH + 4].copy_from_slice(&4_u32.to_ne_bytes());
        buf[base + TYPE..base + TYPE + 4].copy_from_slice(&2_i32.to_ne_bytes());
        buf[base + FILEID..base + FILEID + 8]
            .copy_from_slice(&0x0102_0304_0506_0708_u64.to_ne_bytes());
        buf[base + 44..base + 48].copy_from_slice(b"abc\0");

        assert_eq!(abi::entry_length(&buf, 100), Ok(52));
        assert_eq!(entry_name(&buf, 100), Some(b"abc".as_slice()));
        assert_eq!(abi::entry_name_len(&buf, 100), Ok(3));
        assert_eq!(abi::entry_name_offset(&buf, 100), Ok(44));
        assert_eq!(abi::entry_is_dir(&buf, 100), Ok(1));
        assert_eq!(abi::entry_is_hidden(&buf, 100), Ok(false));
        assert_eq!(abi::entry_file_id(&buf, 100), Ok(0x0102_0304_0506_0708));
    }
}
