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

//! Process-wide initialization and each Runtime's logical networking state.

use std::sync::Mutex;

use windows_sys::Win32::Networking::WinSock::WSANOTINITIALISED;

use super::{HostNetwork, os};
use crate::async_host::{AsyncHostError, AsyncHostResult};

// Serialize startup, allowing a failed attempt to be retried. A successful
// registration lasts until process exit; guest cleanup never calls WSACleanup.
static INITIALIZED: Mutex<bool> = Mutex::new(false);

impl HostNetwork {
    pub(crate) fn init_wsa(&self) -> AsyncHostResult<()> {
        let mut initialized = INITIALIZED.lock().unwrap();
        if !*initialized {
            let error = os::init_wsa();
            if error != 0 {
                return Err(AsyncHostError::Native(error));
            }
            *initialized = true;
        }
        self.winsock_initialized.set(true);
        Ok(())
    }

    pub(crate) fn cleanup_wsa(&self) -> AsyncHostResult<()> {
        if self.winsock_initialized.replace(false) {
            Ok(())
        } else {
            Err(AsyncHostError::Native(WSANOTINITIALISED))
        }
    }

    pub(super) fn check_winsock_initialized(&self) -> AsyncHostResult<()> {
        if self.winsock_initialized.get() {
            Ok(())
        } else {
            Err(AsyncHostError::Native(WSANOTINITIALISED))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::os::windows::io::AsRawSocket;

    use windows_sys::Win32::Networking::WinSock as ws;

    fn assert_winsock_inactive() {
        assert_eq!(
            unsafe { ws::socket(ws::AF_INET as i32, ws::SOCK_STREAM, 0) },
            ws::INVALID_SOCKET
        );
        assert_eq!(unsafe { ws::WSAGetLastError() }, ws::WSANOTINITIALISED);
    }

    #[test]
    fn initialization_is_shared_but_cleanup_only_disables_its_runtime() {
        // No std::net calls in the child: its implicit process-wide startup
        // would hide both premature cleanup and leaked registrations.
        const CHILD: &str = "MOONRUN_TEST_WINSOCK_LIFETIME";
        if std::env::var_os(CHILD).is_none() {
            snapbox::cmd::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "network::winsock::tests::initialization_is_shared_but_cleanup_only_disables_its_runtime",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .timeout(std::time::Duration::from_secs(15))
                .assert()
                .success();
            return;
        }
        assert_winsock_inactive();

        // The embedding application owns an independent native registration.
        assert_eq!(os::init_wsa(), 0);
        let threads: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    let host = HostNetwork::new(None, Default::default(), Default::default());
                    host.init_wsa().unwrap();
                    host.init_wsa().unwrap();
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(unsafe { ws::WSACleanup() }, 0);

        let host = HostNetwork::new(None, Default::default(), Default::default());
        let other = HostNetwork::new(None, Default::default(), Default::default());
        assert_eq!(
            host.make_tcp_socket(4).unwrap_err(),
            AsyncHostError::Native(WSANOTINITIALISED)
        );
        assert_eq!(
            host.make_udp_socket(4, false).unwrap_err(),
            AsyncHostError::Native(WSANOTINITIALISED)
        );
        assert_eq!(
            host.cleanup_wsa(),
            Err(AsyncHostError::Native(WSANOTINITIALISED))
        );
        host.init_wsa().unwrap();
        host.init_wsa().unwrap();
        let socket = host.make_tcp_socket(4).unwrap();
        let mut job = host
            .make_getaddrinfo_job(OsString::from("127.0.0.1"))
            .unwrap();
        assert_eq!(
            other.cleanup_wsa(),
            Err(AsyncHostError::Native(WSANOTINITIALISED))
        );
        other.init_wsa().unwrap();
        host.cleanup_wsa().unwrap();
        assert_eq!(
            host.make_tcp_socket(4).unwrap_err(),
            AsyncHostError::Native(WSANOTINITIALISED)
        );
        assert_eq!(
            host.make_udp_socket(4, false).unwrap_err(),
            AsyncHostError::Native(WSANOTINITIALISED)
        );
        assert_eq!(
            host.make_getaddrinfo_job(OsString::from("127.0.0.1"))
                .unwrap_err(),
            AsyncHostError::Native(WSANOTINITIALISED)
        );
        assert_eq!(
            host.cleanup_wsa(),
            Err(AsyncHostError::Native(WSANOTINITIALISED))
        );
        // Cleanup prevents new work, but preserves existing sockets and Jobs.
        let mut addr = vec![0; os::address::ipv4_addr_size()];
        os::address::init_ip_addr(&mut addr, 0x7f000001, 0).unwrap();
        os::socket::bind(socket.as_socket().unwrap().as_raw_socket(), &addr).unwrap();
        drop(socket);
        assert_eq!(job.run().unwrap(), 0);
        drop(job);
        drop(other.make_tcp_socket(4).unwrap());
        drop(other.make_udp_socket(4, false).unwrap());

        // Reinitializing enables this Runtime again. Dropping Runtimes keeps
        // the one shared registration alive for subsequent Runs.
        host.init_wsa().unwrap();
        drop(host.make_tcp_socket(4).unwrap());
        drop(host.make_udp_socket(4, false).unwrap());
        drop((host, other));
        let socket = unsafe { ws::socket(ws::AF_INET as i32, ws::SOCK_STREAM, 0) };
        assert_ne!(socket, ws::INVALID_SOCKET);
        assert_eq!(unsafe { ws::closesocket(socket) }, 0);
        // Only this isolated test undoes process initialization, just before
        // exit. Exactly one cleanup must exhaust moonrun's registration even
        // after concurrent initialization and multiple Runtime lifetimes.
        assert_eq!(unsafe { ws::WSACleanup() }, 0);
        assert_winsock_inactive();
    }
}
