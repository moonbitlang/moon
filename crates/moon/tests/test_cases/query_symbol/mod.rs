use super::*;

fn query_doc(directory: &str, symbol: &str) -> snapbox::cmd::OutputAssert {
    let sdk = TestDir::new("query_symbol.in");
    // moon-ide finds the bundled core relative to its own executable, including
    // when it falls back to core for a query outside any project.
    std::fs::create_dir(sdk.join("bin")).unwrap();
    let ide = sdk.join(format!("bin/moon-ide{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(&*moonutil::toolchain::BINARIES.moon_ide, &ide).unwrap();

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(sdk.join(directory))
        .env("MOON_HOME", sdk.as_ref())
        .env("MOON_TOOLCHAIN_ROOT", toolchain_root_for_tests())
        .env("MOON_CORE_OVERRIDE", sdk.join("lib/core"))
        .env("MOON_IDE_OVERRIDE", ide)
        .args(["doc", symbol])
        .assert()
        .success()
}

#[test]
fn test_query_not_in_project() {
    query_doc(".", "Marker::new").stdout_eq(snapbox::str![[r#"
package "moonbitlang/core/prelude"
pub fn Marker::new() -> Self
  Construct a marker.

"#]]);
}

#[test]
fn test_query_in_project() {
    query_doc("proj", "status").stdout_eq(snapbox::str![[r#"
package "username/proj" // username/proj@0.1.0
pub fn status() -> Status
  Return the project status.

"#]]);
}
