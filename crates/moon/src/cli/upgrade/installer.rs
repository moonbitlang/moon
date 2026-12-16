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

use anyhow::{Context, Result, bail};
use colored::Colorize;
use dialoguer::Confirm;
use moonutil::MOON_HOME;
use moonutil::toolchain;
use moonutil::version::{VersionItems, get_moon_version, get_moonc_version, get_moonrun_version};
use reqwest::Client;
use std::path::{Path, PathBuf};
use std::time::Instant;
use tokio::time::timeout;

use super::UpgradeSubcommand;

async fn check_latency(url: &str, client: &Client) -> Option<u128> {
    let start = Instant::now();
    let result = timeout(std::time::Duration::from_secs(1), client.get(url).send()).await;

    match result {
        Ok(Ok(resp)) if resp.status().is_success() => Some(start.elapsed().as_millis()),
        _ => None,
    }
}

async fn test_latency() -> Result<&'static str> {
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(1))
        .build()
        .context("Failed to create HTTP client")?;

    let url1 = "https://cli.moonbitlang.com";
    let url2 = "https://cli.moonbitlang.cn";

    let url1_version = format!("{url1}/version.json");
    let url2_version = format!("{url2}/version.json");

    tokio::select! {
        res1 = check_latency(&url1_version, &client) => {
            if res1.is_some() {
                return Ok(url1);
            }
        }
        res2 = check_latency(&url2_version, &client) => {
            if res2.is_some() {
                return Ok(url2);
            }
        }
    }
    Ok(url1) // fall back to the first URL
}

fn check_connectivity() -> anyhow::Result<&'static str> {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async { test_latency().await })
}

fn extract_date(input: &str) -> Option<String> {
    // from the second dot
    input.split('.').nth(2).and_then(|s| {
        // find the first digit
        let start = s.find(|c: char| c.is_ascii_digit())?;
        // take 8 chars from the start
        let date = s[start..].chars().take(8).collect::<String>();
        // ensure the extracted string is 8 chars and all digits
        if date.len() == 8 && date.chars().all(|c| c.is_ascii_digit()) {
            Some(date)
        } else {
            None
        }
    })
}

#[test]
fn test_extract_date() {
    let date1 = extract_date("0.1.20240828 (901ac075 2024-08-28)").unwrap();
    assert_eq!("20240828", date1);
    let date2 = extract_date("v0.1.20240827+848d2bb76").unwrap();
    assert_eq!("20240827", date2);
    assert!(date1 > date2);
}

fn should_upgrade(latest_version_info: &VersionItems) -> Option<bool> {
    let moon_version = get_moon_version();
    let moonrun_version = get_moonrun_version().ok()?;
    let moonc_version = get_moonc_version().ok()?;

    // extract date from moon_version and moonc_version, compare with latest
    let moon_date = extract_date(&moon_version)?;
    let moonrun_date = extract_date(&moonrun_version)?;
    let moonc_date = extract_date(&moonc_version)?;
    let mut should_upgrade = false;
    for item in &latest_version_info.items {
        let latest_date = extract_date(&item.version)?;

        if ((item.name == "moon") && latest_date > moon_date)
            || (item.name == "moonrun" && latest_date > moonrun_date)
            || (item.name == "moonc" && latest_date > moonc_date)
        {
            should_upgrade = true;
        }
    }

    Some(should_upgrade)
}

fn upgrade_home() -> Result<PathBuf> {
    let home = MOON_HOME.root();
    let toolchain_root = toolchain::toolchain_root();
    let canonicalize =
        |path: &Path| dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());

    if canonicalize(home) != canonicalize(&toolchain_root) {
        bail!(
            "moon upgrade only supports toolchains installed under MOON_HOME. Active toolchain root is `{}`, but MOON_HOME is `{}`. Please upgrade this installation with the package manager or installer that owns the toolchain.",
            toolchain_root.display(),
            home.display()
        );
    }

    Ok(home.to_path_buf())
}

pub(super) fn upgrade(cmd: UpgradeSubcommand) -> Result<i32> {
    let h = upgrade_home()?;
    ctrlc::set_handler(upgrade_dialoguer_ctrlc_handler)?;

    println!("Checking network ...");
    let root = if cmd.base_url.is_none() {
        check_connectivity()?.to_string()
    } else {
        cmd.base_url.as_deref().unwrap().to_string()
    };
    println!("  Use {root}");

    let download_page = if root.contains("moonbitlang.cn") {
        "https://www.moonbitlang.cn/download"
    } else {
        "https://www.moonbitlang.com/download"
    };

    println!("Checking latest toolchain version ...");
    let version_url = format!("{root}/version.json");
    if !cmd.force && !cmd.dev {
        // if any step(network request, serde json...) fail, just do upgrade
        if let Ok(data) = reqwest::blocking::get(version_url)
            && let Ok(latest_version_info) = data.json::<VersionItems>()
            && let Some(false) = should_upgrade(&latest_version_info)
        {
            println!(
                "Your toolchain is up to date. You can use `moon upgrade --force` to force upgrade."
            );
            return Ok(0);
        }
    }

    println!("{}", "Warning: moon upgrade is highly experimental.".bold());
    let msg = format!("If you encounter any problems, please reinstall by visit {download_page}");
    println!("{}", msg.bold());
    if !cmd.non_interactive {
        let confirm = Confirm::new()
            .with_prompt(format!(
                "Will install to {}. Continue?",
                h.display().to_string().bold()
            ))
            .default(true)
            .interact()?;
        if confirm {
            do_upgrade(&cmd, &root)?;
        }
    } else {
        do_upgrade(&cmd, &root)?;
    }
    println!("{}", "Done".green().bold());
    Ok(0)
}

fn do_upgrade(cmd: &UpgradeSubcommand, root: &str) -> Result<i32> {
    #[cfg(unix)]
    do_upgrade_unix(cmd, root)?;

    #[cfg(windows)]
    windows::do_upgrade_windows(cmd, root)?;

    Ok(0)
}

#[cfg(unix)]
fn do_upgrade_unix(cmd: &UpgradeSubcommand, root: &str) -> Result<i32> {
    let exe = "sh";
    let args = [
        "-c".to_string(),
        format!(
            "curl -fsSL {}/install/unix.sh | {}bash",
            root,
            if cmd.dev {
                "MOONBIT_INSTALL_DEV=1 "
            } else {
                ""
            },
        ),
    ];
    let hint = format!("{} {} '{}'", exe, args[0], args[1..].join(" "));
    let status = std::process::Command::new(exe)
        .args(args)
        .status()
        .with_context(|| format!("failed to execute command: {hint}"))?;

    match status.code() {
        Some(0) => Ok(0),
        _ => bail!("failed to execute command: {}", hint),
    }
}

fn upgrade_dialoguer_ctrlc_handler() {
    #[cfg(windows)]
    let _guard = windows::DETACHING_COMMANDS.lock().unwrap();

    let _ = dialoguer::console::Term::stdout().show_cursor();
    std::process::exit(1);
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::Mutex;

    // Ctrl-C may exit the process once both command names are back in place.
    pub(super) static DETACHING_COMMANDS: Mutex<()> = Mutex::new(());

    fn detach_running_commands() -> Result<()> {
        let moon = std::env::current_exe().context("failed to find running moon.exe")?;
        let bin = MOON_HOME.bin_dir();
        if !bin.is_dir()
            || !same_file::is_same_file(
                moon.parent().context("missing executable directory")?,
                &bin,
            )?
        {
            return Ok(());
        }

        let _guard = DETACHING_COMMANDS.lock().unwrap();
        // The Windows installer opens this file with FileShare.None. Release it
        // after preparing bin so PowerShell can acquire it for publication.
        let _install_lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(MOON_HOME.root().join(".install.lock"))
            .context("failed to lock the MoonBit installation")?;

        let moonx = bin.join("moonx.exe");
        let linked =
            !moonx.is_symlink() && moonx.try_exists()? && same_file::is_same_file(&moon, &moonx)?;
        let staged = tempfile::tempdir_in(MOON_HOME.root())?;
        let copy = staged.path().join("moon.exe");
        fs::copy(&moon, &copy).context("failed to stage moon.exe")?;

        // The installer checks every executable in bin, including cleanup helpers.
        let moved = self_replace::self_delete_outside_path(&bin);
        // The library can move moon.exe before reporting a helper startup error.
        if !moon.try_exists()? {
            // The running image now has a name outside bin, so Windows lets us
            // replace its remaining hard link with the runnable copy.
            let target = if linked { &moonx } else { &moon };
            let replaced = fs::rename(&copy, target).with_context(|| {
                format!(
                    "failed to replace {} from {}",
                    target.display(),
                    staged.into_path().display()
                )
            });
            if linked {
                // A rename leaves moonx usable on success or failure. Link moon
                // back to whichever file is there before propagating the error.
                fs::hard_link(&moonx, &moon).context("failed to relink moon.exe to moonx.exe")?;
            }
            replaced?;
        }
        moved.context("failed to move running moon.exe")
    }

    pub(super) fn do_upgrade_windows(cmd: &UpgradeSubcommand, root: &str) -> Result<i32> {
        detach_running_commands()?;
        let exe = which::which("pwsh.exe").unwrap_or_else(|_| "powershell.exe".into());
        let url = format!("{root}/install/powershell.ps1");
        let mut command = std::process::Command::new(&exe);
        command
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "RemoteSigned",
                "-Command",
                "Invoke-RestMethod -Uri $env:MOON_INSTALLER_URL -ErrorAction Stop | Invoke-Expression",
            ])
            .env("MOON_INSTALLER_URL", &url)
            // Let each PowerShell edition load its own modules, including Expand-Archive.
            .env_remove("PSModulePath");
        if cmd.dev {
            command.env("MOONBIT_INSTALL_DEV", "1");
        }
        let status = command
            .status()
            .with_context(|| format!("failed to launch {}", exe.display()))?;
        if !status.success() {
            bail!("{} failed to run {url} ({status})", exe.display());
        }
        Ok(0)
    }
}
