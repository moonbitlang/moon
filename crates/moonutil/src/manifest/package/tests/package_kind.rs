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
fn convert_pkgtype_derives_is_main_and_force_link() {
    let cases = [
        ("library", false, false),
        ("executable", true, false),
        ("foreign_library", false, true),
    ];
    for (kind, want_is_main, want_force_link) in cases {
        let source = format!(r#"pkgtype(kind: "{kind}")"#);
        let (pkg, _) = convert_test_pkg_dsl(&source, false).unwrap();
        assert_eq!(pkg.is_main, want_is_main, "is_main for kind {kind}");
        assert_eq!(
            pkg.force_link, want_force_link,
            "force_link for kind {kind}"
        );
    }
}

#[test]
fn convert_pkgtype_defaults_to_library_when_absent() {
    let source = "";
    let (pkg, _) = convert_test_pkg_dsl(source, false).unwrap();
    assert!(!pkg.is_main);
    assert!(!pkg.force_link);
}

#[test]
fn convert_pkgtype_conflicts_with_is_main() {
    for (source, spellings, locations) in [
        (
            "pkgtype(kind: \"library\")\r\n// \"is-main\"\r\noptions(\"猫\": {\"is-main\": false}, \"is-main\": true)",
            ["pkgtype", r#""is-main""#],
            "  `pkgtype` at moon.pkg:1:1\n  `is-main` at moon.pkg:3:34",
        ),
        (
            "options = {\"is_main\": true}; pkgtype = {\"kind\": \"library\"}",
            [r#""is_main""#, "pkgtype"],
            "  `is_main` at moon.pkg:1:12\n  `pkgtype` at moon.pkg:1:30",
        ),
        (
            "options(pkgtype: {\"kind\": \"library\"}, is_main: true)",
            ["pkgtype", "is_main"],
            "  `pkgtype` at moon.pkg:1:9\n  `is_main` at moon.pkg:1:39",
        ),
    ] {
        let error = parse_package(
            source,
            Path::new("moon.pkg"),
            false,
            &UserLog::new(log::LevelFilter::Error),
            &UserLog::new(log::LevelFilter::Error),
        )
        .unwrap_err()
        .downcast::<crate::manifest::ManifestFieldError>()
        .unwrap();
        assert_eq!(error.error_code, 4192);
        assert_eq!(error.source_text.as_deref(), Some(source));
        assert_eq!(error.path, Path::new("moon.pkg"));
        assert_eq!(
            error.message,
            "`pkgtype(kind: \"library\")` conflicts with `is-main: true`"
        );
        assert_eq!(
            error
                .declarations
                .iter()
                .map(|(_, span)| &source[span.bytes.clone()])
                .collect::<Vec<_>>(),
            spellings,
        );
        assert_eq!(
            error.to_string(),
            format!(
                "[E4192] `pkgtype(kind: \"library\")` conflicts with `is-main: true` in moon.pkg.\n{locations}"
            ),
        );
    }
}

#[test]
fn json_pkgtype_conflicts_with_is_main() {
    let manifest =
        serde_json_lenient::from_str(r#"{"pkgtype":{"kind":"executable"},"is-main":false}"#)
            .unwrap();
    let error = convert_test_pkg_json(manifest, false)
        .unwrap_err()
        .downcast::<crate::manifest::ManifestFieldError>()
        .unwrap();
    assert_eq!(error.error_code, 4192);
    assert_eq!(error.path, Path::new("moon.pkg.json"));
    assert!(error.declarations.is_empty());
    assert_eq!(
        error.to_string(),
        "[E4192] `pkgtype(kind: \"executable\")` conflicts with `is-main: false` in moon.pkg.json."
    );
}

#[test]
fn convert_pkgtype_conflicts_with_link_bool() {
    for (source, keys, message) in [
        (
            "pkgtype(kind: \"library\")\r\noptions(\"猫\": false, \"link\": true)",
            ["pkgtype", r#""link""#],
            "`pkgtype(kind: \"library\")` conflicts with `link: true`",
        ),
        (
            "options(link: false)\npkgtype(kind: \"foreign_library\")",
            ["link", "pkgtype"],
            "`pkgtype(kind: \"foreign_library\")` conflicts with `link: false`",
        ),
    ] {
        let error = convert_test_pkg_dsl(source, false)
            .unwrap_err()
            .downcast::<ManifestFieldError>()
            .unwrap();
        assert_eq!(error.error_code, 4192);
        assert_eq!(error.message, message);
        assert_eq!(error.source_text.as_deref(), Some(source));
        assert_eq!(
            error
                .declarations
                .iter()
                .map(|(_, span)| &source[span.bytes.clone()])
                .collect::<Vec<_>>(),
            keys
        );
    }
}

#[test]
fn json_pkgtype_conflicts_with_link_bool() {
    let manifest =
        serde_json_lenient::from_str(r#"{"pkgtype":{"kind":"library"},"link":true}"#).unwrap();
    let error = convert_test_pkg_json(manifest, false)
        .unwrap_err()
        .downcast::<ManifestFieldError>()
        .unwrap();
    assert!(error.declarations.is_empty());
    assert_eq!(
        error.to_string(),
        "[E4192] `pkgtype(kind: \"library\")` conflicts with `link: true` in moon.pkg.json."
    );
}

#[test]
fn convert_pkgtype_accepts_redundant_consistent_flags() {
    let source = r#"
pkgtype(kind: "executable")
options("is-main": true)
"#;
    let (pkg, _) = convert_test_pkg_dsl(source, false).unwrap();
    assert!(pkg.is_main);
    assert!(!pkg.force_link);
}

#[test]
fn convert_pkgtype_foreign_library_allows_structured_link() {
    // A structured `link: { ... }` is pure config, not a force-link signal,
    // so it must not conflict with `pkgtype`.
    let source = r#"
pkgtype(kind: "foreign_library")
options("link": { "js": { "format": "esm" } })
"#;
    let (pkg, _) = convert_test_pkg_dsl(source, false).unwrap();
    assert!(!pkg.is_main);
    assert!(pkg.force_link);
    assert!(pkg.link.is_some());
}
