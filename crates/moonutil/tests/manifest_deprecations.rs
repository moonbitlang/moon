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

use moonutil::manifest::{read_module_manifest, warn_module_manifest};
use moonutil::user_log::UserLog;

#[test]
fn prebuild_stdin_warning_describes_the_protocol_without_running_the_script() {
    let dir = tempfile::tempdir().unwrap();
    for (filename, source) in [
        (
            "moon.mod",
            "name = \"test/prebuild\"\noptions(\"--moonbit-unstable-prebuild\": \"build.js\")",
        ),
        (
            "moon.mod.json",
            r#"{"name":"test/prebuild","--moonbit-unstable-prebuild":"build.js"}"#,
        ),
    ] {
        let path = dir.path().join(filename);
        std::fs::write(&path, source).unwrap();
        let (format, module) = read_module_manifest(dir.path(), true).unwrap();
        std::fs::remove_file(path).unwrap();
        for level in [log::LevelFilter::Warn, log::LevelFilter::Error] {
            let (log, capture) = UserLog::captured(level);
            warn_module_manifest(dir.path(), format, &module, &log);
            let actual: Vec<_> = capture
                .take()
                .into_iter()
                .map(|entry| entry.message)
                .collect();
            let expected = if level == log::LevelFilter::Warn {
                vec![
                    "Legacy stdin JSON for prebuild script `build.js` in module `test/prebuild` is deprecated and will be removed; read `MOON_MOD`, `MOON_BUILD_DIR`, and the other `MOON_*` environment variables instead.",
                ]
            } else {
                vec![]
            };
            assert_eq!(actual, expected);
        }
    }
}
