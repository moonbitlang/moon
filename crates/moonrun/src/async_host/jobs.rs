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

use std::cell::RefCell;
use std::rc::Rc;

use super::{AsyncHostError, AsyncHostResult, HandleKey, Job};
use crate::runtime::{Handles, HostKeys, HostResourceKind};

// Jobs are one-shot work items with result handles. Once a Job leaves this
// table for synchronous execution or worker submission, its slot stays reserved
// until the Job returns or the guest detaches it with free_job.
enum HostJobState {
    Ready(Job),
    Reserved,
    ResultReady(Job),
}

pub(super) struct JobTable {
    jobs: Handles<HostJobState>,
}

impl JobTable {
    pub(super) fn new(keys: Rc<RefCell<HostKeys>>) -> Self {
        Self {
            jobs: Handles::new(keys, HostResourceKind::Job),
        }
    }

    pub(super) fn insert_job(&mut self, job: Job) -> HandleKey {
        self.jobs.insert(HostJobState::Ready(job))
    }

    pub(super) fn visible_job(&self, key: HandleKey) -> AsyncHostResult<&Job> {
        match self.jobs.get(key) {
            Some(HostJobState::Ready(job) | HostJobState::ResultReady(job)) => Ok(job),
            _ => Err(AsyncHostError::Badf),
        }
    }

    pub(super) fn visible_job_mut(&mut self, key: HandleKey) -> AsyncHostResult<&mut Job> {
        match self.jobs.get_mut(key) {
            Some(HostJobState::Ready(job) | HostJobState::ResultReady(job)) => Ok(job),
            _ => Err(AsyncHostError::Badf),
        }
    }

    pub(super) fn ready_job_mut(&mut self, key: HandleKey) -> AsyncHostResult<&mut Job> {
        match self.jobs.get_mut(key) {
            Some(HostJobState::Ready(job)) => Ok(job),
            _ => Err(AsyncHostError::Badf),
        }
    }

    pub(super) fn take_ready_job(&mut self, key: HandleKey) -> AsyncHostResult<Job> {
        let slot = self.jobs.get_mut(key).ok_or(AsyncHostError::Badf)?;
        match std::mem::replace(slot, HostJobState::Reserved) {
            HostJobState::Ready(job) => Ok(job),
            other => {
                *slot = other;
                Err(AsyncHostError::Badf)
            }
        }
    }

    pub(super) fn restore_job(&mut self, key: HandleKey, job: Job) -> Option<Job> {
        match self.jobs.get_mut(key) {
            Some(slot @ HostJobState::Reserved) => {
                *slot = HostJobState::ResultReady(job);
                None
            }
            _ => Some(job),
        }
    }

    pub(super) fn restore_unrun_job(&mut self, key: HandleKey, job: Job) -> Option<Job> {
        match self.jobs.get_mut(key) {
            Some(slot @ HostJobState::Reserved) => {
                *slot = HostJobState::Ready(job);
                None
            }
            _ => Some(job),
        }
    }

    pub(super) fn take_for_free(&mut self, key: HandleKey) -> AsyncHostResult<Option<Job>> {
        match self.jobs.remove(key) {
            Some(HostJobState::Ready(job) | HostJobState::ResultReady(job)) => Ok(Some(job)),
            // The worker owns an in-flight Job. Removing its reservation
            // detaches the guest handle; completion will discard the result.
            Some(HostJobState::Reserved) => Ok(None),
            None => Err(AsyncHostError::Badf),
        }
    }

    pub(super) fn leak_summary(&self) -> Option<String> {
        (!self.jobs.is_empty()).then(|| format!("jobs={}", self.jobs.len()))
    }
}
