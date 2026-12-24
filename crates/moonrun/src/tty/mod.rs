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

//! Controlling-terminal Host Domain, authorization, and platform primitives.

mod os;
#[cfg(all(test, unix))]
mod tests;
#[cfg(all(test, windows))]
mod windows_tests;

use crate::async_host::{AsyncHostError, AsyncHostResult};
use crate::filesystem::{FsOperation, HostFs};
use crate::resource::{Resource, ResourceRef};

#[cfg(test)]
pub(crate) const PORTED_SYMBOLS: &[crate::upstream::PortedSymbol] = os::PORTED_SYMBOLS;

/// The Resources behind `tty/open`, in the order the guest receives them. On
/// Unix one descriptor serves as both input and output, so the guest can
/// register it on the event bus.
pub(crate) struct TtyResources {
    #[cfg(unix)]
    pub(crate) terminal: Resource,
    #[cfg(windows)]
    pub(crate) input: Resource,
    #[cfg(windows)]
    pub(crate) output: Resource,
}

impl TtyResources {
    /// The number of Handles `tty/open` writes.
    #[cfg(unix)]
    pub(crate) const COUNT: usize = 1;
    #[cfg(windows)]
    pub(crate) const COUNT: usize = 2;

    pub(crate) fn into_resources(self) -> [Resource; Self::COUNT] {
        #[cfg(unix)]
        return [self.terminal];
        #[cfg(windows)]
        return [self.input, self.output];
    }
}

/// Controlling-terminal authorization and operations for one Runtime.
pub(crate) struct HostTty {
    allowed: bool,
}

impl HostTty {
    pub(crate) fn new(allowed: bool) -> Self {
        Self { allowed }
    }

    /// Fail unless the policy allows terminal access. Checked on every
    /// operation that opens or changes the terminal mode, since a guest may
    /// also reach the terminal through a filesystem Handle.
    fn authorize(&self) -> AsyncHostResult<()> {
        if !self.allowed {
            crate::policy::sandbox_denied("terminal access", None)?;
        }
        Ok(())
    }

    /// Open the controlling terminal, see [`TtyResources`]: `[terminal]` on
    /// Unix, `[input, output]` on Windows.
    pub(crate) fn open(&self) -> AsyncHostResult<TtyResources> {
        self.authorize()?;
        os::open()
    }

    /// Return the current terminal state, see [`state_size`].
    pub(crate) fn get_state(
        &self,
        input: &Resource,
        #[cfg(windows)] output: &Resource,
    ) -> AsyncHostResult<Vec<u8>> {
        self.authorize()?;
        os::get_state(
            input,
            #[cfg(windows)]
            output,
        )
    }

    /// Apply a terminal state, see [`state_size`].
    pub(crate) fn set_state(
        &self,
        input: &Resource,
        #[cfg(windows)] output: &Resource,
        state: &[u8],
    ) -> AsyncHostResult<()> {
        self.authorize()?;
        os::set_state(
            input,
            #[cfg(windows)]
            output,
            state,
        )
    }

    /// Return `(rows << 32) | cols`.
    pub(crate) fn size(&self, output: &Resource) -> AsyncHostResult<i64> {
        os::size(output)
    }
}

/// The size of a state: the kernel `struct termios2` on Linux (44 bytes),
/// `struct termios` on macOS (72 bytes), and the input and output console
/// modes as little-endian `u32` on Windows (8 bytes). The guest interprets
/// these layouts.
pub(crate) fn state_size() -> usize {
    os::STATE_SIZE
}

/// Read console input records as UTF-16. Return `TTY_READ_RESIZED` (`-1`) for
/// a resize without input; a resize read along with input sets `resized`.
///
/// Only Windows needs this Job: on Unix the guest reads the terminal through
/// the event bus, and Unix reports this operation as unavailable (`ENOSYS`).
pub(crate) fn read_console_input(
    filesystem: &HostFs,
    input: &mut Option<ResourceRef>,
    #[cfg(windows)] cancel: &Resource,
    len: u32,
    result: &mut Option<Vec<u16>>,
    resized: &mut bool,
) -> AsyncHostResult<i64> {
    filesystem.authorize(FsOperation::ReadResource(
        input.as_deref().ok_or(AsyncHostError::Badf)?.file_grant(),
    ))?;
    let input = input.take().ok_or(AsyncHostError::Badf)?;

    #[cfg(windows)]
    {
        os::read_console_input(&input, cancel, len, result, resized)
    }
    #[cfg(unix)]
    {
        let _ = (input, len, result, resized);
        Err(AsyncHostError::Native(libc::ENOSYS))
    }
}
