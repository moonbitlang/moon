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

//! Resource Handle ownership, including the reserved invalid and stdio entries.
//! Removing a Handle retires guest access. Jobs can keep an acquired Resource
//! alive until they finish or release it.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use super::{
    AsyncHostError, AsyncHostResult, HandleKey, HostHandle, handle_from_key, key_from_handle,
};
use crate::filesystem::RawFile as RawFd;
use crate::resource::{Resource, ResourceClass, ResourceRef};
use crate::runtime::{Handles, HostKeys, HostResourceKind, StdioStream};

pub(super) struct ResourceHandles {
    resources: Handles<ResourceRef>,
    invalid_resource: HandleKey,
    stdio_resources: [HandleKey; 3],
}

impl ResourceHandles {
    pub(super) fn new(keys: Rc<RefCell<HostKeys>>, stdio_raw_handles: [Option<RawFd>; 3]) -> Self {
        let mut resources = Handles::new(keys, HostResourceKind::Resource);
        let invalid_resource = resources.insert(Arc::new(Resource::invalid()));

        let mut stdio_resources = [invalid_resource; 3];
        for (index, raw) in stdio_raw_handles.iter().enumerate() {
            let Some(raw) = raw else {
                continue;
            };
            if let Some(previous) = stdio_raw_handles[..index]
                .iter()
                .position(|previous| previous.as_ref() == Some(raw))
            {
                stdio_resources[index] = stdio_resources[previous];
            } else {
                let key = resources.insert(Arc::new(Resource::stdio_file(*raw)));
                stdio_resources[index] = key;
            }
        }

        Self {
            resources,
            invalid_resource,
            stdio_resources,
        }
    }

    pub(super) fn invalid_fd(&self) -> HostHandle {
        handle_from_key(self.invalid_resource)
    }

    pub(super) fn std_handle(&self, stream: StdioStream) -> AsyncHostResult<HostHandle> {
        let handle = handle_from_key(self.stdio_resources[stream as usize]);
        self.resource(handle)?;
        Ok(handle)
    }

    pub(super) fn resource_ref(&self, handle: HostHandle) -> AsyncHostResult<&ResourceRef> {
        let key = key_from_handle(handle);
        let resource = self.resources.get(key).ok_or(AsyncHostError::Badf)?;
        if resource.is_invalid() {
            return Err(AsyncHostError::Badf);
        }
        Ok(resource)
    }

    pub(super) fn resource(&self, handle: HostHandle) -> AsyncHostResult<&Resource> {
        self.resource_ref(handle).map(ResourceRef::as_ref)
    }

    pub(super) fn resource_of_class(
        &self,
        handle: HostHandle,
        class: ResourceClass,
    ) -> AsyncHostResult<&Resource> {
        let resource = self.resource(handle)?;
        if resource.resource_class() != class {
            return Err(AsyncHostError::Inval);
        }
        Ok(resource)
    }

    pub(super) fn acquire_resource(&self, handle: HostHandle) -> AsyncHostResult<ResourceRef> {
        self.resource_ref(handle).map(Arc::clone)
    }

    pub(super) fn acquire_resource_of_class(
        &self,
        handle: HostHandle,
        class: ResourceClass,
    ) -> AsyncHostResult<ResourceRef> {
        let resource = self.resource_ref(handle)?;
        if resource.resource_class() != class {
            return Err(AsyncHostError::Inval);
        }
        Ok(Arc::clone(resource))
    }

    pub(super) fn acquire_socket(&self, handle: HostHandle) -> AsyncHostResult<ResourceRef> {
        let resource = self.resource_ref(handle)?;
        if !resource.resource_class().is_socket() {
            return Err(AsyncHostError::Inval);
        }
        Ok(Arc::clone(resource))
    }

    pub(super) fn remove_resource(&mut self, handle: HostHandle) -> AsyncHostResult<ResourceRef> {
        let key = key_from_handle(handle);
        if key == self.invalid_resource || self.stdio_resources.contains(&key) {
            return Err(AsyncHostError::Badf);
        }
        self.resources.remove(key).ok_or(AsyncHostError::Badf)
    }

    pub(super) fn insert_resource(&mut self, resource: Resource) -> HostHandle {
        let key = self.resources.insert(Arc::new(resource));
        handle_from_key(key)
    }

    pub(super) fn resource_count_excluding_reserved(&self) -> usize {
        self.resources
            .iter()
            .filter(|(key, resource)| {
                *key != self.invalid_resource
                    && !self.stdio_resources.contains(key)
                    && !resource.is_invalid()
            })
            .count()
    }

    pub(super) fn leak_summary(&self) -> Option<String> {
        let mut leaks = Vec::new();
        if !self
            .resources
            .get(self.invalid_resource)
            .is_some_and(|resource| resource.is_invalid())
        {
            leaks.push("invalid_resource=invalid".to_string());
        }
        let resources = self.resource_count_excluding_reserved();
        if resources != 0 {
            leaks.push(format!("resources={resources}"));
        }
        (!leaks.is_empty()).then(|| leaks.join(", "))
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::fd::AsRawFd;
    #[cfg(windows)]
    use std::os::windows::io::AsRawHandle;

    use super::*;

    #[test]
    fn reserved_resources_share_stdio_aliases_and_reject_close() {
        let file = tempfile::tempfile().unwrap();
        #[cfg(unix)]
        let raw = file.as_raw_fd();
        #[cfg(windows)]
        let raw = file.as_raw_handle();
        let keys = Rc::new(RefCell::new(HostKeys::default()));
        let mut resources = ResourceHandles::new(keys.clone(), [Some(raw), Some(raw), None]);
        let [input, output, absent] = resources.stdio_resources;
        assert_eq!(input, output);
        assert_eq!(absent, resources.invalid_resource);
        assert_eq!(
            resources.std_handle(StdioStream::Stdin),
            Ok(handle_from_key(input))
        );
        assert_eq!(
            resources.std_handle(StdioStream::Stdout),
            Ok(handle_from_key(output))
        );
        assert_eq!(
            resources.std_handle(StdioStream::Stderr),
            Err(AsyncHostError::Badf)
        );
        for key in [input, output, absent] {
            assert!(matches!(
                resources.remove_resource(handle_from_key(key)),
                Err(AsyncHostError::Badf)
            ));
        }
        assert!(resources.leak_summary().is_none());
        drop(resources);
        for key in [input, output, absent] {
            assert_eq!(keys.borrow().kind(key), None);
        }
        // Reserved entries borrow stdio; only their Handle registrations retire.
        assert!(file.metadata().is_ok());
    }
}
