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

//! Inputs for blocking reads, writes and file locks. Preparation authorizes
//! the operation before moving anything out of the Job. The request owns the
//! open file across attempts, so execution only needs to borrow the request.

use crate::async_host::{AsyncHostError, AsyncHostResult};
use crate::filesystem::{FsOperation, HostFs};
use crate::resource::ResourceRef;

#[derive(Debug)]
pub(super) struct ReadRequest {
    pub(super) file: ResourceRef,
    pub(super) len: usize,
    pub(super) position: Option<u64>,
}

impl ReadRequest {
    pub(super) fn prepare(
        filesystem: &HostFs,
        file: &mut Option<ResourceRef>,
        len: u32,
        position: i64,
    ) -> AsyncHostResult<Self> {
        filesystem.authorize(FsOperation::ReadResource(
            file.as_deref().ok_or(AsyncHostError::Badf)?.file_grant(),
        ))?;
        let len = usize::try_from(len).map_err(|_| AsyncHostError::Fault)?;
        Ok(Self {
            file: file.take().ok_or(AsyncHostError::Badf)?,
            len,
            position: u64::try_from(position).ok(),
        })
    }
}

#[derive(Debug)]
pub(super) struct WriteRequest {
    pub(super) file: ResourceRef,
    pub(super) data: Vec<u8>,
    pub(super) position: Option<u64>,
}

impl WriteRequest {
    pub(super) fn prepare(
        filesystem: &HostFs,
        file: &mut Option<ResourceRef>,
        data: &mut Vec<u8>,
        position: i64,
    ) -> AsyncHostResult<Self> {
        filesystem.authorize(FsOperation::WriteResource(
            file.as_deref().ok_or(AsyncHostError::Badf)?.file_grant(),
        ))?;
        Ok(Self {
            file: file.take().ok_or(AsyncHostError::Badf)?,
            data: std::mem::take(data),
            position: u64::try_from(position).ok(),
        })
    }
}

#[derive(Debug)]
pub(super) struct FlockRequest {
    pub(super) file: ResourceRef,
    pub(super) exclusive: bool,
}

impl FlockRequest {
    pub(super) fn prepare(
        filesystem: &HostFs,
        file: &mut Option<ResourceRef>,
        exclusive: bool,
    ) -> AsyncHostResult<Self> {
        filesystem.authorize(FsOperation::Lock {
            file: file.as_deref().ok_or(AsyncHostError::Badf)?.file_grant(),
            exclusive,
        })?;
        Ok(Self {
            file: file.take().ok_or(AsyncHostError::Badf)?,
            exclusive,
        })
    }
}
