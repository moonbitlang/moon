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

//! Wasm-backend-neutral network operations owned by one moonrun Runtime.

mod dns;
mod job;
#[cfg(windows)]
mod overlapped;
mod socket;
#[cfg(windows)]
mod winsock;

#[cfg(windows)]
pub(crate) use os::overlapped::AcceptBuffer;
pub(crate) mod os;

use std::cell::RefCell;
#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(windows)]
use std::os::windows::io::AsRawSocket;
use std::rc::Rc;

use self::os::IpFamily;
use self::os::address;
use crate::async_host::{AsyncHostError, AsyncHostResult};
use crate::policy::{NetOperation, NetPolicy, ResolvedConnectRule};
use crate::resource::{Resource, ResourceClass, ResourceRef};
use crate::runtime::{Handles, HostKeys, HostResourceKind};

pub(crate) use job::Job;

/// Permission-backed host networking shared by imports and Jobs.
///
/// `AsyncHost` owns this module together with Resource Handles and asynchronous
/// lifecycle. This module concentrates network authorization and the
/// policy-bearing socket operations that must not depend on a Wasm engine or
/// its guest-memory representation.
pub(crate) struct HostNetwork {
    policy: Option<NetPolicy>,
    diagnostics: crate::diagnostics::PolicyDiagnostics,
    addr_infos: RefCell<Handles<dns::HostAddrInfo>>,
    // DNS results are Runtime provenance, not part of the cloneable policy.
    resolved_connect: RefCell<Vec<ResolvedConnectRule>>,
    #[cfg(windows)]
    winsock_initialized: std::cell::Cell<bool>,
}

impl HostNetwork {
    pub(crate) fn new(
        policy: Option<NetPolicy>,
        keys: Rc<RefCell<HostKeys>>,
        diagnostics: crate::diagnostics::PolicyDiagnostics,
    ) -> Self {
        Self {
            policy,
            diagnostics,
            addr_infos: RefCell::new(Handles::new(keys, HostResourceKind::AddrInfo)),
            resolved_connect: RefCell::new(Vec::new()),
            #[cfg(windows)]
            winsock_initialized: std::cell::Cell::new(false),
        }
    }

    pub(crate) fn make_bind_job(&self, socket: ResourceRef, addr: Vec<u8>) -> AsyncHostResult<Job> {
        self.check_bind(&addr)?;
        Ok(Job::bind(socket, addr))
    }

    fn check_bind(&self, addr: &[u8]) -> AsyncHostResult<()> {
        self.policy.as_ref().map_or(Ok(()), |policy| {
            policy
                .check_socket(
                    NetOperation::Bind,
                    address::socket_addr(addr)?,
                    &self.resolved_connect.borrow(),
                )
                .map_err(|denied| {
                    self.diagnostics.report(&denied);
                    AsyncHostError::PermissionDenied
                })
        })
    }

    fn check_connect(&self, addr: &[u8]) -> AsyncHostResult<()> {
        self.policy.as_ref().map_or(Ok(()), |policy| {
            policy
                .check_socket(
                    NetOperation::Connect,
                    address::socket_addr(addr)?,
                    &self.resolved_connect.borrow(),
                )
                .map_err(|denied| {
                    self.diagnostics.report(&denied);
                    AsyncHostError::PermissionDenied
                })
        })
    }
}

/// Decode the async IP family selector before invoking native socket operations.
fn decode_ip_family(family: i32) -> AsyncHostResult<IpFamily> {
    match family {
        4 => Ok(IpFamily::V4),
        6 => Ok(IpFamily::V6),
        _ => Err(AsyncHostError::Inval),
    }
}

#[cfg(unix)]
fn raw_socket(resource: &Resource) -> AsyncHostResult<os::RawSocket> {
    if !resource.resource_class().is_socket() {
        return Err(AsyncHostError::Inval);
    }
    Ok(resource.as_fd()?.as_raw_fd())
}

#[cfg(windows)]
fn raw_socket(resource: &Resource) -> AsyncHostResult<os::RawSocket> {
    if !resource.resource_class().is_socket() {
        return Err(AsyncHostError::Inval);
    }
    Ok(resource.as_socket()?.as_raw_socket())
}

fn raw_socket_of_class(
    resource: &Resource,
    class: ResourceClass,
) -> AsyncHostResult<os::RawSocket> {
    if resource.resource_class() != class {
        return Err(AsyncHostError::Inval);
    }
    raw_socket(resource)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::sync::Arc;

    use crate::policy::{self, Policy};

    fn network(policy: Option<Policy>) -> HostNetwork {
        let network = HostNetwork::new(
            policy.as_ref().map(Policy::network),
            Rc::default(),
            Default::default(),
        );
        #[cfg(windows)]
        network.init_wsa().unwrap();
        network
    }

    #[test]
    fn address_validation_stays_inside_policy_checks() {
        let unrestricted = network(None);
        assert_eq!(unrestricted.check_bind(&[]), Ok(()));
        assert_eq!(unrestricted.check_connect(&[]), Ok(()));

        let dir = tempfile::tempdir().unwrap();
        let policy_file = dir.path().join("deny-all.toml");
        std::fs::write(&policy_file, "").unwrap();
        let (policy, _) = policy::load_file(&policy_file).unwrap();
        let report_path = dir.path().join("report.log");
        let restricted = HostNetwork::new(
            Some(policy.network()),
            Rc::default(),
            crate::diagnostics::PolicyDiagnostics::new(
                std::fs::File::create(&report_path).unwrap(),
            ),
        );
        assert_eq!(
            restricted.check_bind(&[]).unwrap_err().errno(),
            AsyncHostError::Fault.errno()
        );
        assert_eq!(
            restricted.check_connect(&[]).unwrap_err().errno(),
            AsyncHostError::Fault.errno()
        );

        let mut addr = vec![0; address::ipv6_addr_size()];
        address::init_ipv6_addr(&mut addr, &std::net::Ipv6Addr::LOCALHOST.octets(), 443, 0)
            .unwrap();
        // Address interpretation and authorization still precede Resource validation.
        assert_eq!(
            restricted.bind(&Resource::invalid(), &addr),
            Err(AsyncHostError::PermissionDenied)
        );
        assert_eq!(
            restricted.check_connect(&addr),
            Err(AsyncHostError::PermissionDenied)
        );
        assert_eq!(
            std::fs::read_to_string(report_path).unwrap(),
            "Sandbox policy blocked network bind: \"[::1]:443\"\nSandbox policy blocked network connect: \"[::1]:443\"\n"
        );
    }

    #[test]
    fn tcp_and_udp_operations_reject_the_other_resource_class() {
        let network = network(None);
        let tcp = network.make_tcp_socket(4).unwrap();
        let udp = network.make_udp_socket(4, false).unwrap();
        let mut addr = vec![0; address::ipv4_addr_size()];
        address::init_ip_addr(&mut addr, 0x7f000001, 1234).unwrap();

        assert_eq!(network.listen(&udp), Err(AsyncHostError::Inval));
        assert_eq!(network.connect_udp(&tcp, &addr), Err(AsyncHostError::Inval));
    }

    #[test]
    fn bind_propagates_socket_errors() {
        let network = network(None);
        let first = network.make_tcp_socket(4).unwrap();
        let second = network.make_tcp_socket(4).unwrap();
        let mut addr = vec![0; address::ipv4_addr_size()];
        address::init_ip_addr(&mut addr, 0x7f000001, 0).unwrap();
        network.bind(&first, &addr).unwrap();
        network.getsockname(&first, &mut addr).unwrap();

        assert!(network.bind(&second, &addr).is_err());
    }

    #[test]
    fn listen_checks_bind_policy_for_unbound_socket() {
        let dir = tempfile::tempdir().unwrap();
        let policy_file = dir.path().join("deny-all.toml");
        std::fs::write(&policy_file, "").unwrap();
        let (policy, _) = policy::load_file(&policy_file).unwrap();
        let network = network(Some(policy));
        let socket = network.make_tcp_socket(4).unwrap();

        assert_eq!(
            network.listen(&socket),
            Err(AsyncHostError::PermissionDenied)
        );
    }

    #[test]
    fn job_preparation_checks_network_policy() {
        let dir = tempfile::tempdir().unwrap();
        let policy_file = dir.path().join("deny-all.toml");
        std::fs::write(&policy_file, "").unwrap();
        let (policy, _) = policy::load_file(&policy_file).unwrap();
        let network = network(Some(policy));
        let mut addr = vec![0; address::ipv4_addr_size()];
        address::init_ip_addr(&mut addr, 0x7f000001, 1234).unwrap();

        assert_eq!(
            network
                .make_bind_job(Arc::new(Resource::invalid()), addr)
                .unwrap_err(),
            AsyncHostError::PermissionDenied
        );
        assert_eq!(
            network
                .make_getaddrinfo_job(OsString::from("localhost"))
                .unwrap_err(),
            AsyncHostError::PermissionDenied
        );
    }
}
