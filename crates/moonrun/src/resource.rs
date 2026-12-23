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

//! Host-owned file and network resources.

use std::sync::{Arc, Mutex};

use crate::async_host::{AsyncHostError, AsyncHostResult};
use crate::filesystem::{FileGrant, RawFile};

#[cfg(unix)]
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
#[cfg(all(test, windows))]
use std::os::windows::io::AsRawSocket;
#[cfg(windows)]
use std::os::windows::io::{
    AsHandle, AsRawHandle, AsSocket, BorrowedHandle, BorrowedSocket, FromRawHandle, FromRawSocket,
    OwnedHandle, OwnedSocket, RawHandle, RawSocket,
};

pub(crate) type ResourceRef = Arc<Resource>;

/// A Resource returned by a Job before or after it is exposed through a Handle.
#[derive(Debug)]
pub(crate) enum ResourcePublication {
    Unpublished(Resource),
    Published(u64),
}

#[cfg(unix)]
type OwnedRawFile = OwnedFd;
#[cfg(windows)]
type OwnedRawFile = OwnedHandle;
#[cfg(unix)]
type OwnedRawSocket = OwnedFd;
#[cfg(windows)]
type OwnedRawSocket = OwnedSocket;
#[cfg(unix)]
type RawSocket = RawFd;

#[cfg(unix)]
#[derive(Debug, Clone, Copy)]
pub(crate) enum FileRef<'a> {
    Borrowed(BorrowedFd<'a>),
    Stdio(RawFd),
}

#[cfg(unix)]
impl AsRawFd for FileRef<'_> {
    fn as_raw_fd(&self) -> RawFd {
        match self {
            Self::Borrowed(fd) => fd.as_raw_fd(),
            Self::Stdio(fd) => *fd,
        }
    }
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy)]
pub(crate) enum FileRef<'a> {
    Borrowed(BorrowedHandle<'a>),
    Stdio(RawHandle),
}

#[cfg(windows)]
impl AsRawHandle for FileRef<'_> {
    fn as_raw_handle(&self) -> RawHandle {
        match self {
            Self::Borrowed(handle) => handle.as_raw_handle(),
            Self::Stdio(handle) => *handle,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResourceClass {
    File,
    TcpSocket,
    UdpSocket,
    #[cfg(windows)]
    Process,
}

impl ResourceClass {
    pub(crate) fn is_socket(self) -> bool {
        matches!(self, Self::TcpSocket | Self::UdpSocket)
    }
}

#[derive(Debug)]
pub(crate) struct Resource {
    // The payload is the source of truth for the Resource Class. Keeping TCP
    // and UDP as distinct variants makes mismatched class/socket state
    // unrepresentable.
    payload: ResourcePayload,
    // Native directory enumeration serializes cursor access on the opened resource.
    directory_cursor: Mutex<()>,
}

#[derive(Debug)]
enum ResourcePayload {
    #[cfg(windows)]
    Process(crate::process_tree::ProcessHandle),
    Invalid,
    File {
        raw: OwnedRawFile,
        // Only fd_util/pipe's async write end can be used for interruptible
        // Worker notifications (O_NONBLOCK on Unix, OVERLAPPED on Windows).
        async_pipe_writer: bool,
        grant: FileGrant,
    },
    // Reserved process stdio handle. The guest can use it, but does not own it.
    StdioFile(isize),
    TcpSocket {
        raw: OwnedRawSocket,
        family: i32,
    },
    UdpSocket {
        raw: OwnedRawSocket,
        family: i32,
    },
}

impl Resource {
    #[cfg(windows)]
    pub(crate) fn process(handle: crate::process_tree::ProcessHandle) -> Self {
        Self::from_payload(ResourcePayload::Process(handle))
    }

    #[cfg(windows)]
    pub(crate) fn as_process(&self) -> AsyncHostResult<&crate::process_tree::ProcessHandle> {
        match &self.payload {
            ResourcePayload::Process(handle) => Ok(handle),
            _ => Err(AsyncHostError::Badf),
        }
    }

    pub(crate) fn new(raw: RawFile) -> Self {
        if raw == invalid_raw_file() {
            return Self::invalid();
        }
        Self::from_owned_file(owned_raw_file(raw), FileGrant::UNTRACKED)
    }

    /// Transfer an opened file and its grant into the resource.
    #[cfg(any(unix, windows))]
    pub(crate) fn from_file(file: std::fs::File, grant: FileGrant) -> Self {
        Self::from_owned_file(file.into(), grant)
    }

    fn from_owned_file(raw: OwnedRawFile, grant: FileGrant) -> Self {
        Self::from_payload(ResourcePayload::File {
            raw,
            async_pipe_writer: false,
            grant,
        })
    }

    #[cfg(any(unix, windows))]
    pub(crate) fn async_pipe_writer(file: std::fs::File) -> Self {
        Self::from_payload(ResourcePayload::File {
            raw: file.into(),
            async_pipe_writer: true,
            grant: FileGrant::UNTRACKED,
        })
    }

    pub(crate) fn is_async_pipe_writer(&self) -> bool {
        matches!(
            self.payload,
            ResourcePayload::File {
                async_pipe_writer: true,
                ..
            }
        )
    }

    pub(crate) fn stdio_file(raw: RawFile) -> Self {
        if raw == invalid_raw_file() {
            return Self::invalid();
        }
        Self::from_payload(ResourcePayload::StdioFile(raw as isize))
    }

    pub(crate) fn tcp_socket(raw: RawSocket, family: i32) -> Self {
        if raw == invalid_raw_socket() {
            return Self::invalid();
        }
        Self::from_payload(ResourcePayload::TcpSocket {
            raw: owned_raw_socket(raw),
            family,
        })
    }

    pub(crate) fn udp_socket(raw: RawSocket, family: i32) -> Self {
        if raw == invalid_raw_socket() {
            return Self::invalid();
        }
        Self::from_payload(ResourcePayload::UdpSocket {
            raw: owned_raw_socket(raw),
            family,
        })
    }

    pub(crate) fn invalid() -> Self {
        Self::from_payload(ResourcePayload::Invalid)
    }

    fn from_payload(payload: ResourcePayload) -> Self {
        Self {
            payload,
            directory_cursor: Mutex::new(()),
        }
    }

    pub(crate) fn is_invalid(&self) -> bool {
        matches!(&self.payload, ResourcePayload::Invalid)
    }

    pub(crate) fn resource_class(&self) -> ResourceClass {
        match &self.payload {
            #[cfg(windows)]
            ResourcePayload::Process(_) => ResourceClass::Process,
            ResourcePayload::TcpSocket { .. } => ResourceClass::TcpSocket,
            ResourcePayload::UdpSocket { .. } => ResourceClass::UdpSocket,
            ResourcePayload::Invalid
            | ResourcePayload::File { .. }
            | ResourcePayload::StdioFile(_) => ResourceClass::File,
        }
    }

    #[cfg(all(test, windows))]
    pub(crate) fn raw_identity(&self) -> isize {
        match &self.payload {
            #[cfg(windows)]
            ResourcePayload::Process(_) => -1,
            ResourcePayload::Invalid => -1,
            ResourcePayload::File { raw, .. } => raw.as_handle().as_raw_handle() as isize,
            ResourcePayload::StdioFile(raw) => *raw,
            ResourcePayload::TcpSocket { raw, .. } => raw.as_socket().as_raw_socket() as isize,
            ResourcePayload::UdpSocket { raw, .. } => raw.as_socket().as_raw_socket() as isize,
        }
    }

    #[cfg(unix)]
    pub(crate) fn as_fd(&self) -> AsyncHostResult<BorrowedFd<'_>> {
        match &self.payload {
            ResourcePayload::Invalid => Err(AsyncHostError::Badf),
            ResourcePayload::File { raw, .. } => Ok(raw.as_fd()),
            ResourcePayload::StdioFile(_) => Err(AsyncHostError::Inval),
            ResourcePayload::TcpSocket { raw, .. } => Ok(raw.as_fd()),
            ResourcePayload::UdpSocket { raw, .. } => Ok(raw.as_fd()),
        }
    }

    #[cfg(unix)]
    pub(crate) fn as_file(&self) -> AsyncHostResult<FileRef<'_>> {
        match &self.payload {
            ResourcePayload::Invalid => Err(AsyncHostError::Badf),
            ResourcePayload::File { raw, .. } => Ok(FileRef::Borrowed(raw.as_fd())),
            ResourcePayload::StdioFile(raw) => i32::try_from(*raw)
                .map(FileRef::Stdio)
                .map_err(|_| AsyncHostError::Badf),
            ResourcePayload::TcpSocket { raw, .. } => Ok(FileRef::Borrowed(raw.as_fd())),
            ResourcePayload::UdpSocket { raw, .. } => Ok(FileRef::Borrowed(raw.as_fd())),
        }
    }

    #[cfg(windows)]
    pub(crate) fn as_handle(&self) -> AsyncHostResult<BorrowedHandle<'_>> {
        match &self.payload {
            #[cfg(windows)]
            ResourcePayload::Process(_) => Err(AsyncHostError::Badf),
            ResourcePayload::Invalid => Err(AsyncHostError::Badf),
            ResourcePayload::File { raw, .. } => Ok(raw.as_handle()),
            ResourcePayload::StdioFile(_) => Err(AsyncHostError::Inval),
            ResourcePayload::TcpSocket { .. } | ResourcePayload::UdpSocket { .. } => {
                Err(AsyncHostError::Inval)
            }
        }
    }

    #[cfg(windows)]
    pub(crate) fn as_file(&self) -> AsyncHostResult<FileRef<'_>> {
        match &self.payload {
            #[cfg(windows)]
            ResourcePayload::Process(_) => Err(AsyncHostError::Badf),
            ResourcePayload::Invalid => Err(AsyncHostError::Badf),
            ResourcePayload::File { raw, .. } => Ok(FileRef::Borrowed(raw.as_handle())),
            ResourcePayload::StdioFile(raw) => Ok(FileRef::Stdio(*raw as RawHandle)),
            ResourcePayload::TcpSocket { .. } | ResourcePayload::UdpSocket { .. } => {
                Err(AsyncHostError::Inval)
            }
        }
    }

    #[cfg(windows)]
    pub(crate) fn as_socket(&self) -> AsyncHostResult<BorrowedSocket<'_>> {
        match &self.payload {
            #[cfg(windows)]
            ResourcePayload::Process(_) => Err(AsyncHostError::Badf),
            ResourcePayload::Invalid => Err(AsyncHostError::Badf),
            ResourcePayload::TcpSocket { raw, .. } => Ok(raw.as_socket()),
            ResourcePayload::UdpSocket { raw, .. } => Ok(raw.as_socket()),
            ResourcePayload::File { .. } | ResourcePayload::StdioFile(_) => {
                Err(AsyncHostError::Inval)
            }
        }
    }

    pub(crate) fn file_grant(&self) -> &FileGrant {
        match &self.payload {
            #[cfg(windows)]
            ResourcePayload::Process(_) => &FileGrant::UNTRACKED,
            ResourcePayload::File { grant, .. } => grant,
            ResourcePayload::StdioFile(_) => &FileGrant::STDIO,
            ResourcePayload::Invalid
            | ResourcePayload::TcpSocket { .. }
            | ResourcePayload::UdpSocket { .. } => &FileGrant::UNTRACKED,
        }
    }

    pub(crate) fn socket_family(&self) -> Option<i32> {
        match &self.payload {
            #[cfg(windows)]
            ResourcePayload::Process(_) => None,
            ResourcePayload::TcpSocket { family, .. } => Some(*family),
            ResourcePayload::UdpSocket { family, .. } => Some(*family),
            ResourcePayload::Invalid
            | ResourcePayload::File { .. }
            | ResourcePayload::StdioFile(_) => None,
        }
    }

    pub(crate) fn lock_directory_cursor(&self) -> std::sync::MutexGuard<'_, ()> {
        self.directory_cursor.lock().unwrap()
    }
}

#[cfg(unix)]
fn invalid_raw_file() -> RawFile {
    -1
}

#[cfg(windows)]
fn invalid_raw_file() -> RawFile {
    windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE
}

#[cfg(unix)]
fn invalid_raw_socket() -> RawSocket {
    -1
}

#[cfg(windows)]
fn invalid_raw_socket() -> RawSocket {
    windows_sys::Win32::Networking::WinSock::INVALID_SOCKET as RawSocket
}

#[cfg(unix)]
fn owned_raw_file(raw: RawFile) -> OwnedRawFile {
    // Resource takes ownership of handles returned by platform APIs.
    unsafe { OwnedFd::from_raw_fd(raw) }
}

#[cfg(windows)]
fn owned_raw_file(raw: RawFile) -> OwnedRawFile {
    // Resource takes ownership of handles returned by platform APIs.
    unsafe { OwnedHandle::from_raw_handle(raw) }
}

#[cfg(unix)]
fn owned_raw_socket(raw: RawSocket) -> OwnedRawSocket {
    // Resource takes ownership of sockets returned by platform APIs.
    unsafe { OwnedFd::from_raw_fd(raw) }
}

#[cfg(windows)]
fn owned_raw_socket(raw: RawSocket) -> OwnedRawSocket {
    // Resource takes ownership of sockets returned by platform APIs.
    unsafe { OwnedSocket::from_raw_socket(raw) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owned_file_is_not_an_async_pipe_writer() {
        let file = tempfile::tempfile().unwrap();
        let resource = Resource::from_owned_file(file.into(), FileGrant::UNTRACKED);
        assert!(resource.as_file().is_ok());
        assert!(!resource.is_async_pipe_writer());
    }

    #[test]
    fn stdio_resource_remains_explicitly_unowned() {
        #[cfg(unix)]
        let resource = Resource::stdio_file(0);
        #[cfg(windows)]
        let resource = Resource::stdio_file(1usize as RawHandle);

        assert!(matches!(resource.as_file(), Ok(FileRef::Stdio(_))));
        #[cfg(unix)]
        assert!(matches!(
            resource.as_fd(),
            Err(crate::async_host::AsyncHostError::Inval)
        ));
        #[cfg(windows)]
        assert!(matches!(
            resource.as_handle(),
            Err(crate::async_host::AsyncHostError::Inval)
        ));
    }
}
