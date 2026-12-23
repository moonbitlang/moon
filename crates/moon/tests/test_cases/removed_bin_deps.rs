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

use super::*;

#[test]
fn workspace_sync_warns_about_unknown_member_bin_deps() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.work"), "members = [\"app\"]\n").unwrap();
    std::fs::create_dir(dir.join("app")).unwrap();
    std::fs::write(
        dir.join("app/moon.mod"),
        "name = \"test/member\"\noptions(\"bin-deps\": {\"missing/tool\": \"0.1.0\"})\n",
    )
    .unwrap();
    moon_cmd(&dir)
        .args(["work", "sync"])
        .assert()
        .success()
        .stdout_eq("Workspace manifests are already in sync\n")
        .stderr_eq("Warning: Unknown configuration key `bin-deps` in `[..]/app/moon.mod`.\n");
}

#[test]
fn bin_deps_are_ignored_in_root_and_dependency_manifests() {
    let dir = TestDir::new_empty();
    let moon_home = tempfile::tempdir().unwrap();
    cache_registry_package(
        moon_home.path(),
        "test/dep",
        "0.1.0",
        &[
            (
                "moon.mod",
                b"name = \"test/dep\"\nversion = \"0.1.0\"\noptions(\"bin-deps\": {\"missing/tool\": \"0.1.0\"})\n".to_vec(),
            ),
            ("moon.pkg", b"".to_vec()),
            ("lib.mbt", b"pub fn value() -> Int { 42 }\n".to_vec()),
        ],
    );
    std::fs::write(dir.join("moon.pkg"), "import { \"test/dep\" }\n").unwrap();
    std::fs::write(
        dir.join("lib.mbt"),
        "pub fn value() -> Int { @dep.value() }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("moon.mod"),
        "name = \"test/root\"\nimport { \"test/dep@0.1.0\" }\noptions(\"bin-deps\": {\"missing/tool\": \"0.1.0\"})\n",
    )
    .unwrap();
    moon_cmd(&dir)
        .env("MOON_HOME", moon_home.path())
        .args(["check", "--quiet"])
        .assert()
        .success()
        .stdout_eq("")
        .stderr_eq("");
}
