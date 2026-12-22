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

//! Checked accessors for Linux getdents64 records in native byte order.

const INO: usize = 0;
const RECLEN: usize = 16;
const TYPE: usize = 18;
pub(crate) const NAME: usize = 19;
pub(super) const NAME_MAX: usize = 255;

// Linux fs/readdir.c::filldir64() includes the terminating NUL and rounds the
// entire record up to sizeof(u64).
pub(crate) const BUFFER_MIN_SIZE: usize = (NAME + NAME_MAX + 1).next_multiple_of(size_of::<u64>());

// Each fixed-width accessor requires only the bytes of its field. Name access
// also needs the record length to keep its NUL search within the record.
pub(crate) fn entry_length(buf: &[u8], offset: u32) -> Option<u16> {
    Some(u16::from_ne_bytes(read_field(buf, offset, RECLEN)?))
}

pub(crate) fn entry_name(buf: &[u8], offset: u32) -> Option<&[u8]> {
    let len = usize::from(entry_length(buf, offset)?);
    let record = buf.get(usize::try_from(offset).ok()?..)?.get(..len)?;
    let name = record.get(NAME..)?;
    let end = name.iter().position(|byte| *byte == 0)?;
    Some(&name[..end])
}

pub(crate) fn entry_is_dir(buf: &[u8], offset: u32) -> Option<i32> {
    // Linux d_type values, independent of the platform running the decoder.
    const DT_UNKNOWN: u8 = 0;
    const DT_DIR: u8 = 4;
    match read_field(buf, offset, TYPE)? {
        [DT_UNKNOWN] => Some(-1),
        [DT_DIR] => Some(1),
        [_] => Some(0),
    }
}

pub(crate) fn entry_is_hidden(buf: &[u8], offset: u32) -> Option<bool> {
    Some(entry_name(buf, offset)?.starts_with(b"."))
}

pub(crate) fn entry_file_id(buf: &[u8], offset: u32) -> Option<u64> {
    Some(u64::from_ne_bytes(read_field(buf, offset, INO)?))
}

fn read_field<const N: usize>(buf: &[u8], offset: u32, field: usize) -> Option<[u8; N]> {
    let record = buf.get(usize::try_from(offset).ok()?..)?;
    record.get(field..)?.first_chunk().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_native_fields_at_an_unaligned_offset() {
        const OFFSET: u32 = 3;
        let mut buf = [0; OFFSET as usize + 24];
        let record = &mut buf[OFFSET as usize..];
        let ino = 0x0102_0304_0506_0708_u64;
        record[..8].copy_from_slice(&ino.to_ne_bytes());
        record[16..18].copy_from_slice(&24_u16.to_ne_bytes());
        record[18] = 4; // DT_DIR
        record[19..].copy_from_slice(b".x\xff\0z");

        assert_eq!(entry_length(&buf, OFFSET), Some(24));
        assert_eq!(entry_name(&buf, OFFSET), Some(b".x\xff".as_slice()));
        assert_eq!(entry_is_dir(&buf, OFFSET), Some(1));
        assert_eq!(entry_is_hidden(&buf, OFFSET), Some(true));
        assert_eq!(entry_file_id(&buf, OFFSET), Some(ino));

        buf[OFFSET as usize + TYPE] = 0; // DT_UNKNOWN
        assert_eq!(entry_is_dir(&buf, OFFSET), Some(-1));
        buf[OFFSET as usize + TYPE] = 8; // DT_REG
        assert_eq!(entry_is_dir(&buf, OFFSET), Some(0));
    }

    #[test]
    fn rejects_out_of_bounds_fields() {
        let buf = [0; 24];
        assert_eq!(entry_length(&buf[..RECLEN + 1], 0), None);
        assert_eq!(entry_is_dir(&buf[..TYPE], 0), None);
        assert_eq!(entry_file_id(&buf, u32::MAX), None);
        assert_eq!(entry_name(&buf, u32::MAX), None);
    }

    #[test]
    fn bounds_name_and_terminator_to_the_declared_record() {
        let mut buf = [b'x'; 25];
        buf[24] = 0;
        buf[RECLEN..TYPE].copy_from_slice(&24_u16.to_ne_bytes());
        // The NUL outside d_reclen cannot terminate this name.
        assert_eq!(entry_name(&buf, 0), None);
        assert_eq!(entry_is_hidden(&buf, 0), None);

        buf[NAME + 1] = 0;
        // An in-bounds NUL is insufficient when the record itself is truncated.
        assert_eq!(entry_name(&buf[..23], 0), None);

        buf[RECLEN..TYPE].copy_from_slice(&18_u16.to_ne_bytes());
        assert_eq!(entry_name(&buf, 0), None);
    }

    #[test]
    fn minimum_buffer_includes_terminator_and_alignment() {
        assert_eq!(BUFFER_MIN_SIZE, 280);
    }
}
