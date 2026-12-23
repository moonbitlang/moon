use super::*;

#[test]
fn obsolete_packaging_filters_are_unknown_module_options() {
    let dir = TestDir::new("test_include_001.in");
    for field in ["include", "exclude"] {
        std::fs::write(
            dir.join("moon.mod"),
            format!("name = \"username/hello\"\nsource = \"src\"\noptions({field}: [])"),
        )
        .unwrap();
        moon_cmd(&dir)
            .arg("check")
            .assert()
            .success()
            .stderr_eq(format!(
                "Warning: Unknown configuration key `{field}` in `[..]/moon.mod`.\n...\n"
            ));
        for args in [
            ["check", "--quiet"].as_slice(),
            ["fmt", "--dry-run", "--quiet"].as_slice(),
        ] {
            moon_cmd(&dir).args(args).assert().success().stderr_eq("");
        }
    }
}
