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

use std::{borrow::Cow, path::Path};

use crate::build_lower::compiler::CmdlineAbstraction;

/// `moon tool compile-zst-c`: decode a zstd-compressed generated C file and
/// feed it to a C compiler either over stdin or via a temporary `.c` file.
#[derive(Debug)]
pub(crate) struct MoonCompileZstC<'a> {
    pub input: Cow<'a, Path>,
    pub temp_file: Option<Cow<'a, Path>>,
    /// The compiler (or compiler wrapper + compiler) command.
    pub compiler: &'a [String],
}

impl CmdlineAbstraction for MoonCompileZstC<'_> {
    fn to_args(&self, args: &mut Vec<String>) {
        args.extend([
            "tool".to_string(),
            "compile-zst-c".to_string(),
            "--input".to_string(),
            self.input.display().to_string(),
        ]);
        if let Some(temp_file) = &self.temp_file {
            args.extend(["--temp-file".to_string(), temp_file.display().to_string()]);
        }
        args.push("--".to_string());
        args.extend(self.compiler.iter().cloned());
    }
}
