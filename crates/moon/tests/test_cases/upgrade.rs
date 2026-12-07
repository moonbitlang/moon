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
use std::ffi::OsStr;
use std::fs;

async fn upgrade_from_fixture(path: &OsStr, flag: &str) -> anyhow::Result<tempfile::TempDir> {
    // Launch the installed copy so Windows must vacate the running moon.exe.
    let home = tempfile::tempdir()?;
    let bin = home.path().join("bin");
    fs::create_dir(&bin)?;
    fs::create_dir(home.path().join("include"))?;
    fs::create_dir_all(home.path().join("lib/core"))?;
    let moon = bin.join(format!("moon{}", std::env::consts::EXE_SUFFIX));
    let moonc = bin.join(format!("moonc{}", std::env::consts::EXE_SUFFIX));
    fs::copy(moon_bin(), &moon)?;
    fs::write(&moonc, "old compiler")?;
    let next = home.path().join("next");
    fs::create_dir(&next)?;
    fs::write(next.join(moon.file_name().unwrap()), "new moon")?;
    fs::write(next.join(moonc.file_name().unwrap()), "new compiler")?;

    #[cfg(unix)]
    let (endpoint, script) = (
        "/install/unix.sh",
        r#"mv -f "$MOON_HOME/next/"* "$MOON_HOME/bin/""#,
    );
    #[cfg(windows)]
    let (endpoint, script) = (
        "/install/powershell.ps1",
        r#"
$ErrorActionPreference = 'Stop'
Compress-Archive -Path "$env:MOON_HOME/next/*" -DestinationPath "$env:MOON_HOME/next.zip"
Expand-Archive -LiteralPath "$env:MOON_HOME/next.zip" -DestinationPath "$env:MOON_HOME/bin" -Force
[IO.File]::WriteAllText("$env:MOON_HOME/edition", $PSVersionTable.PSEdition)
[IO.File]::WriteAllText("$env:MOON_HOME/dev", $env:MOONBIT_INSTALL_DEV)
"#,
    );

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let base_url = format!("http://{}", listener.local_addr()?);
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await?;
        hyper::server::conn::http1::Builder::new()
            .keep_alive(false)
            .serve_connection(
                hyper_util::rt::TokioIo::new(socket),
                hyper::service::service_fn(move |req| async move {
                    assert_eq!(req.uri().path(), endpoint);
                    http::Response::builder()
                        .header("Content-Type", "text/plain")
                        .body(script.to_owned())
                }),
            )
            .await?;
        anyhow::Ok(())
    });

    snapbox::cmd::Command::new(&moon)
        .env("MOON_HOME", home.path())
        .env_remove("MOON_TOOLCHAIN_ROOT")
        .env_remove("MOONBIT_INSTALL_DEV")
        .args([
            "upgrade",
            flag,
            "--non-interactive",
            "--base-url",
            &base_url,
        ])
        .env("PATH", path)
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .assert()
        .success();
    assert_eq!(fs::read(&moon)?, b"new moon");
    assert_eq!(fs::read(&moonc)?, b"new compiler");
    server.await??;
    Ok(home)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn replaces_running_toolchain() -> anyhow::Result<()> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let _home = upgrade_from_fixture(&path, "--force").await?;
    #[cfg(windows)]
    {
        let edition = if which::which("pwsh.exe").is_ok() {
            "Core"
        } else {
            "Desktop"
        };
        assert_eq!(fs::read_to_string(_home.path().join("edition"))?, edition);
        assert_eq!(fs::read_to_string(_home.path().join("dev"))?, "");
    }
    Ok(())
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn falls_back_to_windows_powershell() -> anyhow::Result<()> {
    let powershell = which::which("powershell.exe")?;
    let home = upgrade_from_fixture(powershell.parent().unwrap().as_os_str(), "--dev").await?;
    assert_eq!(fs::read_to_string(home.path().join("edition"))?, "Desktop");
    assert_eq!(fs::read_to_string(home.path().join("dev"))?, "1");
    Ok(())
}

#[test]
fn test_upgrade_refuses_split_toolchain_root() -> anyhow::Result<()> {
    let dir = TestDir::new_empty();
    let moon_home = tempfile::TempDir::new()?;
    let toolchain_root = tempfile::TempDir::new()?;

    // Installation layout is rejected before any runtime or network access.
    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args([
            "upgrade",
            "--force",
            "--non-interactive",
            "--base-url",
            "https://example.invalid",
        ])
        .env("MOON_HOME", moon_home.path())
        .env("MOON_TOOLCHAIN_ROOT", toolchain_root.path())
        .assert()
        .failure()
        .stdout_eq("")
        .stderr_eq("Error: moon upgrade only supports toolchains installed under MOON_HOME. Active toolchain root is `[..]`, but MOON_HOME is `[..]`. Please upgrade this installation with the package manager or installer that owns the toolchain.\n");
    Ok(())
}
