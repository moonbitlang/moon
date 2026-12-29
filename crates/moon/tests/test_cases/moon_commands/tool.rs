#[cfg(unix)]
use crate::moon_cmd;
use crate::util::check;
use crate::{TestDir, get_stdout};
use expect_test::expect;

// Real compressed zstd frames with low-32-bit XXH64 content checksums (`zstd -1 --check`).
#[cfg(unix)]
const PART1_ZST: &[u8] = &[
    0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x48, 0x45, 0x02, 0x00, 0x82, 0xc4, 0x0f, 0x16, 0x90, 0x59, 0x07,
    0xb0, 0x82, 0x96, 0xa4, 0x08, 0x59, 0xbd, 0x01, 0xc1, 0xcc, 0xe8, 0x89, 0x05, 0x12, 0x8c, 0xbf,
    0xbe, 0x07, 0x3a, 0x66, 0x31, 0x81, 0x16, 0xfc, 0xac, 0x8b, 0x7c, 0xad, 0x15, 0x07, 0xcf, 0x57,
    0x06, 0xe0, 0x37, 0xb9, 0xfc, 0x91, 0xa4, 0xb6, 0x66, 0xf8, 0xca, 0x0c, 0x3a, 0xce, 0xbf, 0xf5,
    0x2c, 0x94, 0x29, 0x95, 0x9c, 0x07, 0xf4, 0x37, 0x39, 0x1f, 0x14, 0x01, 0x00, 0xd0, 0x81, 0x9a,
    0x63, 0xce, 0xcd, 0xd1, 0x07,
];
#[cfg(unix)]
const PART2_ZST: &[u8] = &[
    0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x48, 0x6d, 0x02, 0x00, 0xa2, 0x44, 0x10, 0x16, 0xa0, 0x57, 0x07,
    0xc0, 0xd6, 0x99, 0x2c, 0x27, 0xb5, 0xdd, 0xe0, 0x9b, 0xaa, 0x70, 0x78, 0x85, 0xf9, 0x18, 0x63,
    0xfc, 0xaa, 0xf3, 0x25, 0xf9, 0x90, 0x07, 0x7e, 0xa2, 0x09, 0x96, 0x8d, 0x66, 0x7c, 0xe4, 0x27,
    0xbe, 0xb7, 0x99, 0x6c, 0x56, 0x50, 0xbb, 0x38, 0x74, 0xdf, 0x73, 0xef, 0x6d, 0x25, 0xa1, 0x2b,
    0xb1, 0x6d, 0x2d, 0x05, 0x95, 0xf1, 0x73, 0x17, 0xf2, 0xcd, 0x0a, 0x1e, 0xa5, 0x02, 0x00, 0x16,
    0x4a, 0x7e, 0xd0, 0x81, 0x9a, 0x63, 0x3b, 0x3e, 0xf2, 0x1f,
];
// Valid compressed empty zstd frame (`zstd -1 --check < /dev/null`).
#[cfg(unix)]
const EMPTY_PAYLOAD_ZST: &[u8] = &[
    0x28, 0xb5, 0x2f, 0xfd, 0x24, 0x00, 0x01, 0x00, 0x00, 0x99, 0xe9, 0xd8, 0x51,
];
// Valid zstd skippable frame carrying 4 metadata bytes.
#[cfg(unix)]
const SKIPPABLE_FRAME_ZST: &[u8] = &[
    0x50, 0x2a, 0x4d, 0x18, 0x04, 0x00, 0x00, 0x00, b'm', b'e', b't', b'a',
];
// Malformed frame: declares Frame_Content_Size = 8, contains 7 bytes (`int x;\n`) with valid checksum.
#[cfg(unix)]
const DECLARED_SIZE_MISMATCH_ZST: &[u8] = &[
    0x28, 0xb5, 0x2f, 0xfd, 0x24, 0x08, 0x39, 0x00, 0x00, b'i', b'n', b't', b' ', b'x', b';',
    b'\n', 0x77, 0xdc, 0xf1, 0xb3,
];

#[test]
#[cfg(unix)]
fn test_tool_exec_shell_applies_cwd_env_and_execs() {
    let dir = TestDir::new_empty();
    let cwd = dir.join("exec-cwd");
    std::fs::create_dir_all(&cwd).expect("failed to create exec cwd");

    moon_cmd(&dir)
        .env("MOON_EXEC_REMOVE", "remove-me")
        .args(["tool", "exec", "--cwd"])
        .arg(&cwd)
        .args([
            "--env",
            "MOON_EXEC_TEST=expected",
            "--unset-env",
            "MOON_EXEC_REMOVE",
            "--shell",
            "pwd -P > cwd.txt; printf '%s' \"$MOON_EXEC_TEST\" > env.txt; printf '%s' \"${MOON_EXEC_REMOVE-unset}\" > unset-env.txt; printf '%s' \"$PPID\" > ppid.txt",
        ])
        .assert()
        .success();

    let actual_cwd = std::fs::read_to_string(cwd.join("cwd.txt"))
        .expect("cwd marker should be written")
        .trim()
        .to_string();
    let expected_cwd = std::fs::canonicalize(&cwd)
        .expect("cwd should canonicalize")
        .display()
        .to_string();
    assert_eq!(actual_cwd, expected_cwd);
    assert_eq!(
        std::fs::read_to_string(cwd.join("env.txt")).expect("env marker should be written"),
        "expected"
    );
    assert_eq!(
        std::fs::read_to_string(cwd.join("unset-env.txt"))
            .expect("unset env marker should be written"),
        "unset"
    );

    let ppid = std::fs::read_to_string(cwd.join("ppid.txt"))
        .expect("ppid marker should be written")
        .parse::<u32>()
        .expect("ppid marker should be a process id");
    assert_eq!(ppid, std::process::id());
}

#[test]
fn test_moon_tool_demangle() {
    let dir = TestDir::new_empty();
    check(
        get_stdout(
            &dir,
            [
                "tool",
                "demangle",
                "_M0FP38username5hello4lib05hello",
                "_M0Lm7$foo.fnS12",
                "plain",
            ],
        ),
        expect![[r#"
            @username/hello/lib0.hello
            foo/12
            plain
        "#]],
    );
}

#[cfg(unix)]
fn expected_multi_frame_c() -> String {
    format!(
        "/* part 1: {} */\nint moon_zst_part1(int x) {{ return x + 1; }}\n/* part 2: {} */\nint moon_zst_part2(int x) {{ return moon_zst_part1(x) + 2; }}\n",
        "padding_text_".repeat(20),
        "more_padding_".repeat(20),
    )
}

#[test]
#[cfg(unix)]
fn test_tool_compile_zst_c_decodes_and_compiles_via_stdin_and_temp_file() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TestDir::new_empty();
    let cc = which::which("cc")
        .or_else(|_| which::which("clang"))
        .or_else(|_| which::which("gcc"))
        .expect("a host C compiler should exist on Unix");

    let mut multi_frame = Vec::with_capacity(
        SKIPPABLE_FRAME_ZST.len() + EMPTY_PAYLOAD_ZST.len() + PART1_ZST.len() + PART2_ZST.len(),
    );
    multi_frame.extend_from_slice(SKIPPABLE_FRAME_ZST);
    multi_frame.extend_from_slice(EMPTY_PAYLOAD_ZST);
    multi_frame.extend_from_slice(PART1_ZST);
    multi_frame.extend_from_slice(PART2_ZST);

    let input = dir.join("sample.c.zst");
    std::fs::write(&input, &multi_frame).expect("write compressed zstd C input");

    // Verify exact decoded bytes across both concatenated compressed frames.
    let captured_stdin = dir.join("captured_stdin.c");
    let capture_stdin_script = dir.join("capture_stdin.sh");
    std::fs::write(&capture_stdin_script, "#!/bin/sh\ncat > \"$1\"\n").unwrap();
    std::fs::set_permissions(
        &capture_stdin_script,
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    moon_cmd(&dir)
        .args([
            "tool",
            "compile-zst-c",
            "--input",
            input.to_string_lossy().as_ref(),
            "--",
            capture_stdin_script.to_string_lossy().as_ref(),
            captured_stdin.to_string_lossy().as_ref(),
        ])
        .assert()
        .success();
    assert_eq!(
        std::fs::read_to_string(&captured_stdin).unwrap(),
        expected_multi_frame_c()
    );

    let stdin_obj = dir.join("sample_stdin.o");
    moon_cmd(&dir)
        .args([
            "tool",
            "compile-zst-c",
            "--input",
            input.to_string_lossy().as_ref(),
            "--",
            cc.to_string_lossy().as_ref(),
            "-c",
            "-o",
            stdin_obj.to_string_lossy().as_ref(),
            "-x",
            "c",
            "-",
        ])
        .assert()
        .success();
    assert!(stdin_obj.is_file());

    let temp_c = dir.join("tmp_dir/sample.c");
    let temp_obj = dir.join("sample_temp.o");
    moon_cmd(&dir)
        .args([
            "tool",
            "compile-zst-c",
            "--input",
            input.to_string_lossy().as_ref(),
            "--temp-file",
            temp_c.to_string_lossy().as_ref(),
            "--",
            cc.to_string_lossy().as_ref(),
            "-c",
            "-o",
            temp_obj.to_string_lossy().as_ref(),
            temp_c.to_string_lossy().as_ref(),
        ])
        .assert()
        .success();
    assert!(temp_obj.is_file());
    assert!(
        !temp_c.exists(),
        "temporary C file must be removed after compilation"
    );

    // Plain C without zstd magic passes through for older moonc compatibility.
    let plain_input = dir.join("plain.c.zst");
    let plain_obj = dir.join("plain.o");
    std::fs::write(&plain_input, "int plain_fn(void) { return 7; }\n").unwrap();
    moon_cmd(&dir)
        .args([
            "tool",
            "compile-zst-c",
            "--input",
            plain_input.to_string_lossy().as_ref(),
            "--",
            cc.to_string_lossy().as_ref(),
            "-c",
            "-o",
            plain_obj.to_string_lossy().as_ref(),
            "-x",
            "c",
            "-",
        ])
        .assert()
        .success();
    assert!(plain_obj.is_file());
}

#[test]
#[cfg(unix)]
fn test_tool_compile_zst_c_errors_and_cleanup() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TestDir::new_empty();
    let mut large_zst = Vec::new();
    for _ in 0..1024 {
        large_zst.extend_from_slice(PART1_ZST);
    }
    let valid_input = dir.join("valid.c.zst");
    std::fs::write(&valid_input, &large_zst).unwrap();

    // Marker-writing script that succeeds if invoked, used to prove invalid
    // inputs/temp-file conflicts fail before spawning the compiler.
    let marker_file = dir.join("compiler_invoked.marker");
    let marker_script = dir.join("marker_ok.sh");
    std::fs::write(&marker_script, "#!/bin/sh\necho ran > \"$1\"\nexit 0\n").unwrap();
    std::fs::set_permissions(&marker_script, std::fs::Permissions::from_mode(0o755)).unwrap();

    // Empty input must fail loudly before spawning the compiler.
    let empty_input = dir.join("empty.c.zst");
    std::fs::write(&empty_input, b"").unwrap();
    moon_cmd(&dir)
        .args([
            "tool",
            "compile-zst-c",
            "--input",
            empty_input.to_string_lossy().as_ref(),
            "--",
            marker_script.to_string_lossy().as_ref(),
            marker_file.to_string_lossy().as_ref(),
        ])
        .assert()
        .failure()
        .stderr_eq(snapbox::str![[r#"
...
[..]is empty[..]
...
"#]]);
    assert!(
        !marker_file.exists(),
        "empty input must fail before invoking compiler"
    );

    // Truncated zstd frame must fail loudly.
    let truncated_input = dir.join("truncated.c.zst");
    std::fs::write(&truncated_input, &PART1_ZST[..PART1_ZST.len() - 5]).unwrap();
    moon_cmd(&dir)
        .args([
            "tool",
            "compile-zst-c",
            "--input",
            truncated_input.to_string_lossy().as_ref(),
            "--",
            "sh",
            "-c",
            "cat >/dev/null",
        ])
        .assert()
        .failure();

    // Corrupted content checksum trailer (low 32 bits of XXH64) must be rejected
    // without flushing buffered bytes to the compiler on drop.
    let mut bad_checksum = PART1_ZST.to_vec();
    *bad_checksum.last_mut().unwrap() ^= 0x01;
    let bad_checksum_input = dir.join("bad_checksum.c.zst");
    std::fs::write(&bad_checksum_input, &bad_checksum).unwrap();
    let captured_bad = dir.join("captured_bad.c");
    let capture_script = dir.join("capture_bad.sh");
    std::fs::write(&capture_script, "#!/bin/sh\ncat > \"$1\"\n").unwrap();
    std::fs::set_permissions(&capture_script, std::fs::Permissions::from_mode(0o755)).unwrap();
    moon_cmd(&dir)
        .args([
            "tool",
            "compile-zst-c",
            "--input",
            bad_checksum_input.to_string_lossy().as_ref(),
            "--",
            capture_script.to_string_lossy().as_ref(),
            captured_bad.to_string_lossy().as_ref(),
        ])
        .assert()
        .failure()
        .stderr_eq(snapbox::str![[r#"
...
[..]zstd frame checksum mismatch[..]
...
"#]]);
    assert!(
        std::fs::read(&captured_bad).unwrap().is_empty(),
        "buffered bytes should be discarded rather than flushed after checksum failure"
    );

    // Malformed frame headers and zero-output zstd streams must be rejected in
    // both stdin and temp-file modes.
    let mut reserved_bit = PART1_ZST.to_vec();
    reserved_bit[4] |= 0x08;
    let invalid_frames: [(&str, &[u8], &str); 4] = [
        (
            "reserved_bit.c.zst",
            &reserved_bit,
            "zstd frame header has reserved bit set",
        ),
        (
            "size_mismatch.c.zst",
            DECLARED_SIZE_MISMATCH_ZST,
            "zstd frame content size mismatch",
        ),
        (
            "empty_payload.c.zst",
            EMPTY_PAYLOAD_ZST,
            "decoded to 0 bytes",
        ),
        (
            "skippable_only.c.zst",
            SKIPPABLE_FRAME_ZST,
            "decoded to 0 bytes",
        ),
    ];
    for (name, bytes, expected_err) in invalid_frames {
        let bad_input = dir.join(name);
        std::fs::write(&bad_input, bytes).unwrap();

        let stdin_out = moon_cmd(&dir)
            .args([
                "tool",
                "compile-zst-c",
                "--input",
                bad_input.to_string_lossy().as_ref(),
                "--",
                "sh",
                "-c",
                "cat >/dev/null",
            ])
            .output()
            .unwrap();
        assert!(!stdin_out.status.success(), "stdin mode must reject {name}");
        let stdin_stderr = String::from_utf8_lossy(&stdin_out.stderr);
        assert!(
            stdin_stderr.contains(expected_err),
            "stdin mode for {name} should report {expected_err:?}, got:\n{stdin_stderr}"
        );

        let temp_bad = dir.join(format!("temp_{name}.c"));
        let temp_out = moon_cmd(&dir)
            .args([
                "tool",
                "compile-zst-c",
                "--input",
                bad_input.to_string_lossy().as_ref(),
                "--temp-file",
                temp_bad.to_string_lossy().as_ref(),
                "--",
                marker_script.to_string_lossy().as_ref(),
                marker_file.to_string_lossy().as_ref(),
            ])
            .output()
            .unwrap();
        assert!(
            !temp_out.status.success(),
            "temp-file mode must reject {name}"
        );
        let temp_stderr = String::from_utf8_lossy(&temp_out.stderr);
        assert!(
            temp_stderr.contains(expected_err),
            "temp-file mode for {name} should report {expected_err:?}, got:\n{temp_stderr}"
        );
        assert!(
            !temp_bad.exists(),
            "temp file for rejected {name} must be cleaned up"
        );
        assert!(
            !marker_file.exists(),
            "temp-file mode for rejected {name} must fail before invoking compiler"
        );
    }

    // Child exiting 0 without consuming all stdin must fail instead of succeeding silently.
    let ignore_stdin_ok = dir.join("ignore_stdin_ok.sh");
    std::fs::write(&ignore_stdin_ok, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&ignore_stdin_ok, std::fs::Permissions::from_mode(0o755)).unwrap();
    moon_cmd(&dir)
        .args([
            "tool",
            "compile-zst-c",
            "--input",
            valid_input.to_string_lossy().as_ref(),
            "--",
            ignore_stdin_ok.to_string_lossy().as_ref(),
        ])
        .assert()
        .failure()
        .stderr_eq(snapbox::str![[r#"
...
[..]exited successfully before reading complete generated C input[..]
...
"#]]);

    // Compiler early exit on stdin must ignore BrokenPipe and return compiler status.
    let fail_script = dir.join("fail.sh");
    std::fs::write(&fail_script, "#!/bin/sh\nexit 17\n").unwrap();
    std::fs::set_permissions(&fail_script, std::fs::Permissions::from_mode(0o755)).unwrap();
    moon_cmd(&dir)
        .args([
            "tool",
            "compile-zst-c",
            "--input",
            valid_input.to_string_lossy().as_ref(),
            "--",
            fail_script.to_string_lossy().as_ref(),
        ])
        .assert()
        .code(17);

    // Temp file must still be removed when the compiler fails.
    let temp_c = dir.join("nested/fail.c");
    moon_cmd(&dir)
        .args([
            "tool",
            "compile-zst-c",
            "--input",
            valid_input.to_string_lossy().as_ref(),
            "--temp-file",
            temp_c.to_string_lossy().as_ref(),
            "--",
            fail_script.to_string_lossy().as_ref(),
        ])
        .assert()
        .code(17);
    assert!(
        !temp_c.exists(),
        "temporary C file must be removed after compiler failure"
    );

    // Pre-existing temp file must never be truncated or deleted, and must fail
    // before spawning the compiler whether input is missing or valid.
    let existing = dir.join("preexisting.c");
    std::fs::write(&existing, "/* keep me */\n").unwrap();
    let missing_input = dir.join("missing.c.zst");
    for (input, expected_err) in [
        (&missing_input, "failed to open generated C input"),
        (&valid_input, "file already exists"),
    ] {
        let out = moon_cmd(&dir)
            .args([
                "tool",
                "compile-zst-c",
                "--input",
                input.to_string_lossy().as_ref(),
                "--temp-file",
                existing.to_string_lossy().as_ref(),
                "--",
                marker_script.to_string_lossy().as_ref(),
                marker_file.to_string_lossy().as_ref(),
            ])
            .output()
            .unwrap();
        assert!(!out.status.success());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(expected_err),
            "expected stderr containing {expected_err:?}, got:\n{stderr}"
        );
        assert!(
            !marker_file.exists(),
            "pre-existing temp-file conflict must fail before invoking compiler"
        );
        assert_eq!(
            std::fs::read_to_string(&existing).unwrap(),
            "/* keep me */\n",
            "pre-existing temp file must remain intact"
        );
    }

    // --dry-run is rejected before spawning the compiler.
    moon_cmd(&dir)
        .args([
            "--dry-run",
            "tool",
            "compile-zst-c",
            "--input",
            valid_input.to_string_lossy().as_ref(),
            "--",
            marker_script.to_string_lossy().as_ref(),
            marker_file.to_string_lossy().as_ref(),
        ])
        .assert()
        .failure()
        .stderr_eq(snapbox::str![[r#"
...
[..]dry-run is not supported[..]
...
"#]]);
    assert!(
        !marker_file.exists(),
        "--dry-run must fail before invoking compiler"
    );
}
