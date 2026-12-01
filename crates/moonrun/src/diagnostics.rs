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

//! Host-selected reporting, separate from guest Runtime Stdio and policy rules.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use crate::policy::Denied;

#[derive(Clone)]
pub(crate) struct PolicyDiagnostics(Arc<Mutex<Box<dyn Write + Send>>>);

impl PolicyDiagnostics {
    pub(crate) fn new(writer: impl Write + Send + 'static) -> Self {
        Self(Arc::new(Mutex::new(Box::new(writer))))
    }

    pub(crate) fn report(&self, denied: &Denied) {
        // Reporting cannot replace the authorization result with an I/O error.
        // Keep a whole report together when Runs share this destination.
        if let Ok(mut writer) = self.0.lock() {
            let _ = writer.write_all(format!("{denied}\n").as_bytes());
        }
    }
}

impl Default for PolicyDiagnostics {
    fn default() -> Self {
        Self::new(io::stderr())
    }
}

impl std::fmt::Debug for PolicyDiagnostics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PolicyDiagnostics").finish_non_exhaustive()
    }
}
