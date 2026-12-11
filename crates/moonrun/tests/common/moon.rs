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

use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};

pub(crate) fn moon_bin() -> &'static Path {
    static MOON: LazyLock<PathBuf> = LazyLock::new(|| {
        // Select the workspace's dependency features so Cargo can reuse the
        // moon binary already built by the outer workspace build.
        escargot::CargoBuild::new()
            .manifest_path(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml"))
            .bin("moon")
            .current_release()
            .run()
            .expect("build workspace moon")
            .path()
            .to_owned()
    });
    &MOON
}
