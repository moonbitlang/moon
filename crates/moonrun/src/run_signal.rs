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

use std::fmt;
use std::sync::{Arc, Mutex};
use thiserror::Error;

use crate::async_host::{AsyncHostError, AsyncHostResult};
use crate::upstream::ported_fns;

#[cfg(unix)]
mod sigwait;

#[cfg(windows)]
use crate::poll::{self, CompletionPort};
#[cfg(unix)]
use crate::thread_pool::ThreadPoolCompletionNotifier;
#[cfg(unix)]
pub(crate) use sigwait::SigwaitJob;
#[cfg(unix)]
use sigwait::SigwaitTarget;

/// The sending half of one Run's signal channel.
///
/// Sending does not raise an operating-system signal. The caller chooses
/// which Run receives the signal by choosing its sender.
#[derive(Clone)]
pub struct SignalSender {
    shared: Arc<SignalState>,
}

/// The receiving half of one Run's signal channel.
///
/// Pass this value to [`crate::Engine::run_with_signal_receiver`]. A receiver
/// belongs to exactly one Run and is intentionally not cloneable.
pub struct SignalReceiver {
    shared: Arc<SignalState>,
}

#[cfg(unix)]
struct SignalTargetGuard {
    shared: Arc<SignalState>,
}

#[cfg(unix)]
enum SignalTarget {
    // Older Wasm guests still submit a virtual sigwait Job.
    CompatibilityWaiter(SigwaitTarget),
    Completion(Arc<ThreadPoolCompletionNotifier>),
}

/// An error returned when a signal cannot be delivered to a Run.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum SignalSendError {
    #[error("invalid Run signal")]
    InvalidSignal,
    #[error("the Run signal receiver is disconnected")]
    Disconnected,
    #[error("failed to wake the Run event loop")]
    DeliveryFailed,
}

/// Create a channel for directing signals to one Run.
pub fn signal_channel() -> (SignalSender, SignalReceiver) {
    let shared = Arc::new(SignalState {
        inner: Mutex::new(SignalStateInner {
            receiver_alive: true,
            interested: 0,
            #[cfg(unix)]
            target: None,
            #[cfg(windows)]
            target: None,
        }),
    });
    (
        SignalSender {
            shared: Arc::clone(&shared),
        },
        SignalReceiver { shared },
    )
}

impl SignalSender {
    /// Deliver a signal to this channel's Run.
    ///
    /// `Ok(true)` means the guest accepted the signal. `Ok(false)` means the
    /// guest has not registered interest in it, so a process adapter may apply
    /// its platform's default behavior instead.
    pub fn send(&self, signal: i32) -> Result<bool, SignalSendError> {
        if signal < 0 {
            return Err(SignalSendError::InvalidSignal);
        }
        let bit = signal_bit(signal);

        #[cfg(unix)]
        {
            let state = self
                .shared
                .inner
                .lock()
                .map_err(|_| SignalSendError::Disconnected)?;
            if !state.receiver_alive {
                return Err(SignalSendError::Disconnected);
            }
            if state.interested & bit == 0 {
                return Ok(false);
            }
            // Both Unix targets use nonblocking, coalesced wakeups. Keep the
            // registration lock until acceptance so detach cannot turn an
            // in-flight delivery into an error and process-level fallback.
            match &state.target {
                None => Ok(false),
                Some(SignalTarget::CompatibilityWaiter(target)) => target
                    .send(bit)
                    .map_err(|_| SignalSendError::DeliveryFailed),
                Some(SignalTarget::Completion(target)) => {
                    target
                        .notify_signal(bit)
                        .map_err(|_| SignalSendError::DeliveryFailed)?;
                    Ok(true)
                }
            }
        }

        #[cfg(windows)]
        {
            let event = encode_signal_event(signal);
            let target = {
                let state = self
                    .shared
                    .inner
                    .lock()
                    .map_err(|_| SignalSendError::Disconnected)?;
                if !state.receiver_alive {
                    return Err(SignalSendError::Disconnected);
                }
                if state.interested & bit == 0 {
                    return Ok(false);
                }
                let Some(target) = state.target.clone() else {
                    return Ok(false);
                };
                target
            };
            poll::post_thread_pool_completion(&target, event)
                .map_err(|_| SignalSendError::DeliveryFailed)?;
            Ok(true)
        }
    }
}

impl fmt::Debug for SignalSender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignalSender").finish_non_exhaustive()
    }
}

impl fmt::Debug for SignalReceiver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignalReceiver").finish_non_exhaustive()
    }
}

impl SignalReceiver {
    pub(crate) fn sender(&self) -> SignalSender {
        SignalSender {
            shared: Arc::clone(&self.shared),
        }
    }

    #[cfg(unix)]
    fn attach_target(&self, target: SigwaitTarget) -> Option<SignalTargetGuard> {
        let Ok(mut state) = self.shared.inner.lock() else {
            return None;
        };
        if !state.receiver_alive || state.target.is_some() {
            return None;
        }
        state.target = Some(SignalTarget::CompatibilityWaiter(target));
        Some(SignalTargetGuard {
            shared: Arc::clone(&self.shared),
        })
    }
}

ported_fns! {
impl SignalReceiver {
    #[ported(runtime = "signal.c", original = "moonbit_rt_set_global_cancellation_signals")]
    pub(crate) fn configure(&self, all_signals: &[i32], signals: &[i32]) {
        // `SIGWINCH` is not a cancellation signal, so it is not in
        // `all_signals`. A guest that lists it handles it as a resize; older
        // guests, which cancel on every signal, never list it.
        #[cfg(unix)]
        let supported = signal_mask(all_signals) | signal_bit(libc::SIGWINCH);
        #[cfg(windows)]
        let supported = signal_mask(all_signals);
        self.shared.inner.lock().unwrap().interested = signal_mask(signals) & supported;
    }

    #[ported(runtime = "signal.c", original = "moonbit_rt_start_signal_handler")]
    #[cfg(unix)]
    pub(crate) fn start_signal_handler(
        &self,
        notifier: Arc<ThreadPoolCompletionNotifier>,
    ) -> AsyncHostResult<()> {
        let mut state = self.shared.inner.lock().map_err(|_| AsyncHostError::Inval)?;
        if !state.receiver_alive {
            return Err(AsyncHostError::Inval);
        }
        match &state.target {
            Some(SignalTarget::Completion(_)) => Ok(()),
            Some(SignalTarget::CompatibilityWaiter(_)) => Err(AsyncHostError::Inval),
            None => {
                state.target = Some(SignalTarget::Completion(notifier));
                Ok(())
            }
        }
    }

    #[ported(runtime = "signal.c", original = "moonbit_rt_terminate_signal_handler")]
    #[cfg(unix)]
    pub(crate) fn terminate_signal_handler(&self) {
        let mut state = self.shared.inner.lock().unwrap();
        if let Some(SignalTarget::Completion(target)) = &state.target {
            target.discard_signals();
            state.target = None;
        }
        // A compatibility waiter owns its registration until its Job is dropped.
        state.interested = 0;
    }

    #[ported(runtime = "signal.c", original = "moonbit_rt_set_console_control_handler")]
    #[cfg(windows)]
    pub(crate) fn set_console_control_handler(
        &self,
        add: bool,
        completion_target: Option<CompletionPort>,
    ) -> AsyncHostResult<i32> {
        // The CLI owns the process callback; this selects its per-Run destination.
        let target = if add {
            Some(completion_target.ok_or(AsyncHostError::Badf)?)
        } else {
            None
        };
        self.shared.inner.lock().unwrap().target = target;
        Ok(1)
    }
}
}

#[cfg(unix)]
impl Drop for SignalTargetGuard {
    fn drop(&mut self) {
        let mut state = self.shared.inner.lock().unwrap();
        state.target = None;
    }
}

impl Drop for SignalReceiver {
    fn drop(&mut self) {
        let mut state = self.shared.inner.lock().unwrap();
        state.receiver_alive = false;
        state.target = None;
    }
}

struct SignalState {
    inner: Mutex<SignalStateInner>,
}

struct SignalStateInner {
    receiver_alive: bool,
    interested: u32,
    #[cfg(unix)]
    target: Option<SignalTarget>,
    #[cfg(windows)]
    target: Option<CompletionPort>,
}

#[cfg(windows)]
fn encode_signal_event(signal: i32) -> i32 {
    ((signal as u32) | (1_u32 << 31)) as i32
}

fn signal_bit(signal: i32) -> u32 {
    u32::try_from(signal)
        .ok()
        .and_then(|signal| 1_u32.checked_shl(signal))
        .unwrap_or(0)
}

fn signal_mask(signals: &[i32]) -> u32 {
    signals
        .iter()
        .copied()
        .fold(0, |mask, signal| mask | signal_bit(signal))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_negative_signals() {
        let (sender, _receiver) = signal_channel();
        assert_eq!(sender.send(-1), Err(SignalSendError::InvalidSignal));
    }

    #[test]
    fn sender_disconnects_with_receiver() {
        let (sender, receiver) = signal_channel();
        drop(receiver);
        assert_eq!(sender.send(2), Err(SignalSendError::Disconnected));
    }

    #[cfg(unix)]
    #[test]
    fn resize_signal_is_delivered_only_when_listed() {
        use std::os::fd::{FromRawFd, OwnedFd};

        let (sender, receiver) = signal_channel();
        let (notifier, recv) = ThreadPoolCompletionNotifier::new().unwrap();
        let _recv = unsafe { OwnedFd::from_raw_fd(recv) };
        let notifier = Arc::new(notifier);
        receiver
            .start_signal_handler(Arc::clone(&notifier))
            .unwrap();
        receiver.configure(&[libc::SIGINT], &[libc::SIGINT]);
        assert_eq!(sender.send(libc::SIGWINCH), Ok(false));

        receiver.configure(&[libc::SIGINT], &[libc::SIGINT, libc::SIGWINCH]);
        assert_eq!(sender.send(libc::SIGWINCH), Ok(true));
        let mut events = [0_u8; 8];
        assert_eq!(notifier.fetch(&mut events).unwrap(), 4);
        assert_eq!(
            i32::from_ne_bytes(events[..4].try_into().unwrap()),
            libc::SIGWINCH | i32::MIN
        );

        // Core lists `SIGWINCH` with every configuration, so clearing the
        // cancellation signals keeps the resize signal.
        receiver.configure(&[libc::SIGINT], &[libc::SIGWINCH]);
        assert_eq!(sender.send(libc::SIGINT), Ok(false));
        assert_eq!(sender.send(libc::SIGWINCH), Ok(true));
        assert_eq!(notifier.fetch(&mut events).unwrap(), 4);
        assert_eq!(
            i32::from_ne_bytes(events[..4].try_into().unwrap()),
            libc::SIGWINCH | i32::MIN
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_signals_are_delivered_only_to_the_selected_run() {
        use windows_sys::Win32::System::Console::CTRL_BREAK_EVENT;

        let signal = CTRL_BREAK_EVENT as i32;
        let (first_sender, first_receiver) = signal_channel();
        let (second_sender, second_receiver) = signal_channel();
        first_receiver.configure(&[signal], &[signal]);
        second_receiver.configure(&[signal], &[signal]);

        let mut first_poll = poll::PollTable::new(Default::default());
        let first = first_poll.create().unwrap();
        let mut second_poll = poll::PollTable::new(Default::default());
        let second = second_poll.create().unwrap();
        first_receiver
            .set_console_control_handler(
                true,
                Some(first_poll.get_mut(first).unwrap().completion_port()),
            )
            .unwrap();
        second_receiver
            .set_console_control_handler(
                true,
                Some(second_poll.get_mut(second).unwrap().completion_port()),
            )
            .unwrap();

        assert_eq!(first_sender.send(signal), Ok(true));
        assert_eq!(
            first_poll.wait(first, 0, &Default::default(), |_| None),
            Ok(Some(1))
        );
        assert_eq!(
            second_poll.wait(second, 0, &Default::default(), |_| None),
            Ok(Some(0))
        );
        let event = first_poll.get_event(first, 0).unwrap();
        assert_eq!(
            first_poll.event_bytes_transferred(event).unwrap(),
            encode_signal_event(signal) as u32
        );

        assert_eq!(second_sender.send(signal), Ok(true));
        assert_eq!(
            second_poll.wait(second, 0, &Default::default(), |_| None),
            Ok(Some(1))
        );
        assert_eq!(
            first_poll.wait(first, 0, &Default::default(), |_| None),
            Ok(Some(0))
        );
        let event = second_poll.get_event(second, 0).unwrap();
        assert_eq!(
            second_poll.event_bytes_transferred(event).unwrap(),
            encode_signal_event(signal) as u32
        );

        drop(first_receiver);
        drop(second_receiver);
        first_poll.remove(first).unwrap().destroy();
        second_poll.remove(second).unwrap().destroy();
    }
}
