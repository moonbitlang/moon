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

mod process_signals;
mod session;

use std::{ffi::OsString, path::Path};

use anyhow::Context;
use clap::Parser;
use clap_lex::OsStrExt;
use moonrun::cli_support::MoonrunCli;

pub(super) use process_signals::ProcessSignals;
pub(super) use session::{CliSession, HostSignalPolicy};

pub(super) fn parse() -> anyhow::Result<MoonrunCli> {
    let mut args: Vec<_> = std::env::args_os().collect();
    // Only argv[1] is a response-file reference. Guest arguments and the
    // tokens read from the file are passed to clap verbatim.
    if let Some(path) = args.get(1).and_then(|arg| arg.strip_prefix("@"))
        && !path.is_empty()
    {
        let path = Path::new(path);
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read moonrun response file {}", path.display()))?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let expanded = moonutil::shlex::split_native_args(text).with_context(|| {
            format!(
                "invalid quoting in moonrun response file {}",
                path.display()
            )
        })?;
        args.splice(1..2, expanded.into_iter().map(OsString::from));
    }
    Ok(MoonrunCli::parse_from(args))
}
