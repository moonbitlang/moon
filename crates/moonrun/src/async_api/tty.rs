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

//! Wasm ABI adaptation for the controlling terminal (`lib/runtime/tty.c`).

use super::context::ImportContext;
use super::provenance::ported_imports;
use crate::async_host::{AsyncHostError, AsyncHostResult};
use crate::guest_memory::GuestMemory;
use crate::tty::TtyResources;

fn errno_result(context: &mut ImportContext<'_>, result: AsyncHostResult<()>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(error) => {
            context.host.record_error(error);
            -1
        }
    }
}

ported_imports! {
/// Fill `dst` with the terminal's Handles, `[terminal]` on Unix and
/// `[input, output]` on Windows. Return `0` on success or the OS error code
/// directly on failure; the guest already knows the platform Handle count.
pub(super) fn open(context: &mut ImportContext<'_>, dst: u32, len: u32) -> i32 {
    const COUNT: u32 = TtyResources::COUNT as u32;
    let result = (|| {
        if len < COUNT {
            return Err(AsyncHostError::Fault);
        }
        // Validate the destination before opening anything.
        context
            .with_memory_mut(|memory| Ok(memory.read_exact_mut(dst, 8 * COUNT).map(|_| ())?))?;
        let handles = context.host.tty_open()?;
        context.with_memory_mut(|memory| {
            for (index, handle) in handles.into_iter().enumerate() {
                let offset = dst
                    .checked_add(8 * index as u32)
                    .ok_or(AsyncHostError::Fault)?;
                memory.write_u64_le(offset, handle)?;
            }
            Ok(())
        })
    })();
    match result {
        Ok(()) => 0,
        Err(error) => error.errno(),
    }
}

#[ported(runtime = "tty.c", original = "moonbit_rt_tty_get_state")]
/// Write the current terminal state, `tty::state_size` bytes, at `dst`.
pub(super) fn get_state(context: &mut ImportContext<'_>, input: u64, output: u64, dst: u32) -> i32 {
    let len = crate::tty::state_size() as u32;
    let result = (|| {
        let state = context.host.tty_get_state(input, output)?;
        context.with_memory_mut(|memory| {
            memory.read_exact_mut(dst, len)?.copy_from_slice(&state);
            Ok(())
        })
    })();
    errno_result(context, result)
}

#[ported(runtime = "tty.c", original = "moonbit_rt_tty_set_state")]
/// Apply the terminal state, `tty::state_size` bytes, read from `src`.
pub(super) fn set_state(context: &mut ImportContext<'_>, input: u64, output: u64, src: u32) -> i32 {
    let len = crate::tty::state_size() as u32;
    let result = (|| {
        let state = context.with_memory_mut(|memory| Ok(memory.read_exact(src, len)?.to_vec()))?;
        context.host.tty_set_state(input, output, &state)
    })();
    errno_result(context, result)
}

#[ported(runtime = "tty.c", original = "moonbit_rt_tty_size")]
/// Return `(rows << 32) | cols`, or `-1` on error with errno recorded.
pub(super) fn size(context: &mut ImportContext<'_>, output: u64) -> i64 {
    match context.host.tty_size(output) {
        Ok(size) => size,
        Err(error) => {
            context.host.record_error(error);
            -1
        }
    }
}
}
