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

//! Generic stat ABI validation and host-owned result encoding (ADR 0011).

use crate::async_host::{AsyncHostError, AsyncHostResult};
use crate::filesystem::metadata::file_kind_code;
use crate::filesystem::os::stat::{self, StatValues};

pub(super) const STAT_FILE_KIND: u32 = 0x0001;
pub(super) const STAT_FILE_SIZE: u32 = 0x0002;
pub(super) const STAT_DEVICE_ID: u32 = 0x0004;
pub(super) const STAT_FILE_ID: u32 = 0x0008;
pub(super) const STAT_ACCESS_TIME: u32 = 0x0010;
pub(super) const STAT_MODIFY_TIME: u32 = 0x0020;
pub(super) const STAT_CHANGE_TIME: u32 = 0x0040;
pub(super) const STAT_CREATE_TIME: u32 = 0x0080;

pub(crate) const STAT_OPEN_IDENTITY: u32 = STAT_FILE_KIND | STAT_DEVICE_ID | STAT_FILE_ID;

pub(super) const STAT_SUPPORTED_PROPERTY_MASK: u32 = 0x00ff;
pub(super) const STAT_HEADER_LEN: usize = 8;

// Each requested property reserves one word. Timestamps reserve a second
// word for nanoseconds, even when the platform cannot supply the value.
const fn slot_bytes(mask: u32) -> usize {
    let timestamps = STAT_ACCESS_TIME | STAT_MODIFY_TIME | STAT_CHANGE_TIME | STAT_CREATE_TIME;
    (mask.count_ones() + (mask & timestamps).count_ones()) as usize * 8
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StatRequest {
    mask: u32,
    encoded_len: usize,
}

impl StatRequest {
    pub(super) const fn open_identity() -> Self {
        Self {
            mask: STAT_OPEN_IDENTITY,
            encoded_len: STAT_HEADER_LEN + slot_bytes(STAT_OPEN_IDENTITY),
        }
    }

    pub(super) fn new(mask: u32, capacity: u32) -> AsyncHostResult<Self> {
        let header_len = u32::try_from(STAT_HEADER_LEN).map_err(|_| AsyncHostError::Fault)?;
        if mask & !STAT_SUPPORTED_PROPERTY_MASK != 0
            || capacity < header_len
            || capacity > i32::MAX as u32
        {
            return Err(AsyncHostError::Inval);
        }
        let encoded_len = STAT_HEADER_LEN + slot_bytes(mask);
        if encoded_len > capacity as usize {
            return Err(AsyncHostError::Inval);
        }
        Ok(Self { mask, encoded_len })
    }

    pub(super) fn mask(self) -> u32 {
        self.mask
    }

    pub(super) fn fields(self) -> u32 {
        [
            (STAT_FILE_KIND, stat::KIND),
            (STAT_FILE_SIZE, stat::SIZE),
            (STAT_DEVICE_ID, stat::DEVICE_ID),
            (STAT_FILE_ID, stat::FILE_ID),
            (STAT_ACCESS_TIME, stat::ACCESS_TIME),
            (STAT_MODIFY_TIME, stat::MODIFY_TIME),
            (STAT_CHANGE_TIME, stat::CHANGE_TIME),
            (STAT_CREATE_TIME, stat::CREATE_TIME),
        ]
        .into_iter()
        .filter(|(abi, _)| self.mask & abi != 0)
        .fold(0, |fields, (_, field)| fields | field)
    }

    pub(super) fn encoded_len(self) -> usize {
        self.encoded_len
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct PackedStat {
    request: StatRequest,
    bytes: Box<[u8]>,
}

impl PackedStat {
    pub(super) fn new(request: StatRequest, values: StatValues) -> Self {
        let mut bytes = vec![0; request.encoded_len()];
        let mut returned_mask = 0_u32;
        let mut offset = STAT_HEADER_LEN;

        for bit in 0..=STAT_SUPPORTED_PROPERTY_MASK.ilog2() {
            let property = 1_u32 << bit;
            if request.mask() & property == 0 {
                continue;
            }
            let end = offset + slot_bytes(property);
            let slot = &mut bytes[offset..end];
            offset = end;

            let value = match property {
                STAT_FILE_KIND => values
                    .kind
                    .map(|kind| u64::from(file_kind_code(kind) as u32).to_le_bytes()),
                STAT_FILE_SIZE => values.size.map(i64::to_le_bytes),
                STAT_DEVICE_ID => values.device_id.map(u64::to_le_bytes),
                STAT_FILE_ID => values.file_id.map(u64::to_le_bytes),
                _ => {
                    let timestamp = match property {
                        STAT_ACCESS_TIME => values.access_time,
                        STAT_MODIFY_TIME => values.modify_time,
                        STAT_CHANGE_TIME => values.change_time,
                        STAT_CREATE_TIME => values.create_time,
                        _ => unreachable!(),
                    };
                    if let Some(time) = timestamp {
                        slot[..8].copy_from_slice(&time.seconds.to_le_bytes());
                        slot[8..].copy_from_slice(&time.nanoseconds.to_le_bytes());
                        returned_mask |= property;
                    }
                    continue;
                }
            };
            if let Some(value) = value {
                slot.copy_from_slice(&value);
                returned_mask |= property;
            }
        }

        bytes[0..4].copy_from_slice(&(request.encoded_len() as u32).to_le_bytes());
        bytes[4..8].copy_from_slice(&returned_mask.to_le_bytes());
        Self {
            request,
            bytes: bytes.into_boxed_slice(),
        }
    }

    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(super) fn scalar(&self, property: u32) -> Option<u64> {
        if property.count_ones() != 1 || self.request.mask() & property == 0 {
            return None;
        }
        // Read the fixed slot, not the returned-property mask: legacy open
        // getters exposed an unavailable identity value as zero.
        let preceding = self.request.mask() & (property - 1);
        let offset = STAT_HEADER_LEN + slot_bytes(preceding);
        self.bytes
            .get(offset..offset + 8)
            .and_then(|bytes| bytes.try_into().ok())
            .map(u64::from_le_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesystem::os::stat::{FileKind, StatTimestamp};

    #[test]
    fn request_layout_is_stable_for_every_supported_mask() {
        for mask in 0..=STAT_SUPPORTED_PROPERTY_MASK {
            let expected_words = (0..8)
                .filter(|bit| mask & (1 << bit) != 0)
                .map(|bit| if bit < 4 { 1 } else { 2 })
                .sum::<usize>();
            let expected_len = STAT_HEADER_LEN + expected_words * 8;

            let request = StatRequest::new(mask, u32::try_from(expected_len).unwrap()).unwrap();

            assert_eq!(request.mask(), mask);
            assert_eq!(request.encoded_len(), expected_len);

            // Missing earlier properties must still reserve their slots.
            let packed = PackedStat::new(
                request,
                StatValues {
                    create_time: Some(StatTimestamp {
                        seconds: 42,
                        nanoseconds: 123,
                    }),
                    ..StatValues::default()
                },
            );
            if mask & STAT_CREATE_TIME != 0 {
                assert_eq!(
                    &packed.as_bytes()[expected_len - 16..expected_len - 8],
                    &42_i64.to_le_bytes()
                );
                assert_eq!(packed.scalar(STAT_CREATE_TIME), Some(42));
            } else {
                assert_eq!(packed.scalar(STAT_CREATE_TIME), None);
            }
        }
    }

    #[test]
    fn request_rejects_unknown_properties_and_short_buffers() {
        assert_eq!(StatRequest::new(0x0100, 8), Err(AsyncHostError::Inval));
        assert_eq!(StatRequest::new(0, 7), Err(AsyncHostError::Inval));
        assert_eq!(StatRequest::new(0, u32::MAX), Err(AsyncHostError::Inval));
        assert_eq!(
            StatRequest::new(STAT_CREATE_TIME, 23),
            Err(AsyncHostError::Inval)
        );
    }

    #[test]
    fn packed_result_uses_fixed_little_endian_slots_and_returned_mask() {
        let mask = STAT_FILE_KIND | STAT_FILE_SIZE | STAT_MODIFY_TIME | STAT_CREATE_TIME;
        let request = StatRequest::new(mask, 56).unwrap();
        let packed = PackedStat::new(
            request,
            StatValues {
                kind: Some(FileKind::Directory),
                size: None,
                modify_time: Some(StatTimestamp {
                    seconds: -2,
                    nanoseconds: 123,
                }),
                create_time: None,
                ..StatValues::default()
            },
        );

        assert_eq!(packed.as_bytes().len(), 56);
        assert_eq!(&packed.as_bytes()[0..4], &56_u32.to_le_bytes());
        assert_eq!(
            &packed.as_bytes()[4..8],
            &(STAT_FILE_KIND | STAT_MODIFY_TIME).to_le_bytes()
        );
        assert_eq!(&packed.as_bytes()[8..16], &2_u64.to_le_bytes());
        assert_eq!(&packed.as_bytes()[16..24], &[0; 8]);
        assert_eq!(&packed.as_bytes()[24..32], &(-2_i64).to_le_bytes());
        assert_eq!(&packed.as_bytes()[32..40], &123_i64.to_le_bytes());
        assert_eq!(&packed.as_bytes()[40..56], &[0; 16]);
        assert_eq!(packed.scalar(STAT_FILE_KIND), Some(2));
        assert_eq!(packed.scalar(STAT_FILE_SIZE), Some(0));
        assert_eq!(packed.scalar(STAT_DEVICE_ID), None);
    }
}
