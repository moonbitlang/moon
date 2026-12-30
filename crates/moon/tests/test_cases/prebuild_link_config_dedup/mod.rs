use crate::{TestDir, get_stdout_with_envs};

/// The blackbox test executable shares its package with the source target, so
/// the package's prebuild link flags must be applied only once.
#[test]
fn test_prebuild_link_config_not_duplicated_in_blackbox_test() {
    let dir = TestDir::new("prebuild_link_config_dedup/prebuild_link_config_dedup.in");
    let cc = if cfg!(windows) { "cl" } else { "cc" };
    let test_stdout = get_stdout_with_envs(
        &dir,
        ["test", "--target", "native", "--dry-run"],
        [("MOON_CC", cc), ("MOON_SEPARATE_COMPILATION", "1")],
    );
    println!("{}", &test_stdout);

    let blackbox_links = test_stdout
        .lines()
        .filter(|line| line.starts_with("cc ") && line.contains("link.blackbox_test.exe"))
        .collect::<Vec<_>>();
    assert_eq!(blackbox_links.len(), 1, "blackbox test link not found");

    let count = blackbox_links[0].matches(" -lresolv").count();
    assert_eq!(
        count, 1,
        "expected one -lresolv in blackbox link, got {count}: {}",
        blackbox_links[0]
    );
}
