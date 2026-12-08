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

use std::path::{Path, PathBuf};

use moonutil::target::TargetBackend;

use super::CmdlineAbstraction;

pub(crate) struct MooncGenTestInfo<'a> {
    pub files: &'a [PathBuf],
    pub doctest_only_files: &'a [PathBuf],
    pub output: &'a Path,
    pub target_backend: TargetBackend,
    pub include_doctests: bool,
    pub patch_file: Option<&'a Path>,
}

impl CmdlineAbstraction for MooncGenTestInfo<'_> {
    fn to_args(&self, args: &mut Vec<String>) {
        args.extend(["gen-test-info".into(), "-json".into()]);
        for file in self.files {
            args.push(dunce::simplified(file).display().to_string());
        }
        for file in self.doctest_only_files {
            args.extend([
                "-doctest-only".into(),
                dunce::simplified(file).display().to_string(),
            ]);
        }
        if self.include_doctests {
            args.push("-include-doctests".into());
        }
        if let Some(patch) = self.patch_file {
            args.extend([
                "-patch-file".into(),
                dunce::simplified(patch).display().to_string(),
            ]);
        }
        args.extend(["-target".into(), self.target_backend.to_flag().into()]);
        args.extend([
            "-o".into(),
            dunce::simplified(self.output).display().to_string(),
        ]);
    }
}
