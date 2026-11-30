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

use std::path::Path;

use super::CmdlineAbstraction;

/// Render the test entry point using the compiler's test metadata.
pub(crate) struct MoonGenTestDriver<'a> {
    pub input_metadata: &'a Path,
    pub output_driver: &'a Path,
    pub pkg_name: &'a str,
    pub bench: bool,
    pub enable_coverage: bool,
    pub coverage_package_override: Option<&'a str>,
    pub max_concurrent_tests: Option<u32>,
    pub async_runtime_package: &'a str,
}

impl CmdlineAbstraction for MoonGenTestDriver<'_> {
    fn to_args(&self, args: &mut Vec<String>) {
        args.extend([
            "generate-test-driver".into(),
            "--input-metadata".into(),
            dunce::simplified(self.input_metadata).display().to_string(),
            "--output-driver".into(),
            dunce::simplified(self.output_driver).display().to_string(),
            "--pkg-name".into(),
            self.pkg_name.into(),
            "--async-runtime-package".into(),
            self.async_runtime_package.into(),
        ]);
        if self.bench {
            args.push("--bench".into());
        }
        if self.enable_coverage {
            args.push("--enable-coverage".into());
        }
        if let Some(coverage_override) = self.coverage_package_override {
            args.push(format!("--coverage-package-override={coverage_override}"));
        }
        if let Some(limit) = self.max_concurrent_tests {
            args.extend(["--max-concurrent-tests".into(), limit.to_string()]);
        }
    }
}
