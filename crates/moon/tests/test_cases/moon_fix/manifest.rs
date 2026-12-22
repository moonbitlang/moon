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
fn fix_migrates_is_main_to_an_executable_package() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/mainflag\"\n").unwrap();
    std::fs::write(dir.join("main.mbt"), "fn main {}\n").unwrap();
    let path = dir.join("moon.pkg");
    let before = "// 猫\r\noptions(\"is-main\": true); // keep\r\n";
    let after = "// 猫\r\npkgtype(kind: \"executable\"); // keep\r\n";
    std::fs::write(&path, before).unwrap();
    moon_cmd(&dir)
        .args(["fix", "--diff", "--warn-list=-27"])
        .assert()
        .success()
        .stdout_eq("");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    moon_cmd(&dir).args(["fix", "."]).assert().success();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), after);
    moon_cmd(&dir)
        .args(["check", "--output-json", "--quiet"])
        .assert()
        .success()
        .stdout_eq("");

    // Fix still collects both proposals when manifest warnings are errors.
    std::fs::write(&path, "options(is_main: true, link: false)\n").unwrap();
    moon_cmd(&dir)
        .args(["fix", ".", "--warn-list=@27"])
        .assert()
        .success();
    let fixed = std::fs::read_to_string(&path).unwrap();
    assert!(fixed.contains("pkgtype(kind: \"executable\")"), "{fixed}");
    assert!(
        !fixed.contains("is_main") && !fixed.contains("link"),
        "{fixed}"
    );
    moon_cmd(&dir)
        .args(["check", "--quiet", "--output-json"])
        .assert()
        .success()
        .stdout_eq("");
}

#[test]
fn fix_removes_only_the_selected_packages_redundant_link() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/fixlink\"\n").unwrap();
    let source = "pkgtype(kind: \"library\")\noptions(link: false, \"future\": true)\n";
    std::fs::write(dir.join("moon.pkg"), source).unwrap();
    std::fs::write(dir.join("a.mbt"), "pub fn answer() -> Int { 42 }\n").unwrap();
    moon_cmd(&dir)
        .args(["fix", "--diff", "a.mbt"])
        .assert()
        .success()
        .stdout_eq("");
    moon_cmd(&dir)
        .args(["fix", "--diff", "--warn-list=-27"])
        .assert()
        .success()
        .stdout_eq("");
    moon_cmd(&dir)
        .args(["fix", "--diff"])
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
--- a/moon.pkg
+++ b/moon.pkg
@@ -1,2 +1,2 @@
 pkgtype(kind: "library")
-options(link: false, "future": true)
+options("future": true)

"#]]);
    assert_eq!(
        std::fs::read_to_string(dir.join("moon.pkg")).unwrap(),
        source
    );
    let sibling = dir.join("sibling");
    std::fs::create_dir(&sibling).unwrap();
    std::fs::write(sibling.join("moon.pkg"), source).unwrap();
    std::fs::write(sibling.join("a.mbt"), "pub fn answer() -> Int { 17 }\n").unwrap();
    moon_cmd(&dir).args(["fix", "."]).assert().success();
    assert_eq!(
        std::fs::read_to_string(dir.join("moon.pkg")).unwrap(),
        source.replace("link: false, ", "")
    );
    assert_eq!(
        std::fs::read_to_string(sibling.join("moon.pkg")).unwrap(),
        source
    );
    moon_cmd(&dir)
        .args(["fix", "--diff", "."])
        .assert()
        .success()
        .stdout_eq("");
}

#[test]
fn fix_preserves_package_kind_and_surrounding_manifest_text() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/manifestfix\"\n").unwrap();
    std::fs::write(dir.join("lib.mbt"), "pub fn answer() -> Int { 42 }\n").unwrap();
    let path = dir.join("moon.pkg");
    for (before, after) in [
        (
            "options(link: true); // keep\r\n",
            "pkgtype(kind: \"foreign_library\"); // keep\r\n",
        ),
        (
            "// 猫\r\noptions(\"é\": true, link: true, \"末\": true)\r\n",
            "pkgtype(kind: \"foreign_library\")\r\n// 猫\r\noptions(\"é\": true, \"末\": true)\r\n",
        ),
        // Both fixes use coordinates in the same original CRLF input.
        (
            "// 😀\r\noptions(\r\n  is_main: false, warn_list: \"\",\r\n  link: false, proof_enabled: false,\r\n)\r\n",
            "// 😀\r\noptions(\r\n  warn_list: \"\",\r\n  proof_enabled: false,\r\n)\r\n",
        ),
        ("options(is_main: false); // keep\r\n", " // keep\r\n"),
        (
            "pkgtype(kind: \"library\")\noptions(\"is-main\": false, \"future\": true)\n",
            "pkgtype(kind: \"library\")\noptions(\"future\": true)\n",
        ),
        (
            "options(is_main: // keep\n false)\n",
            "options(is_main: // keep\n false)\n",
        ),
        // A structured link requires choosing a kind. Even a boolean migration
        // must preserve a comment between the key and its value.
        ("options(link: {})\n", "options(link: {})\n"),
        (
            "options(link: // keep\n false)\n",
            "options(link: // keep\n false)\n",
        ),
    ] {
        std::fs::write(&path, before).unwrap();
        moon_cmd(&dir).args(["fix", "."]).assert().success();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), after);
        moon_cmd(&dir)
            .args(["fix", "--diff"])
            .assert()
            .success()
            .stdout_eq("");
    }
}
