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

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use hyper::body::Bytes;
use sha2::{Digest, Sha256};

struct Server {
    api: String,
    requests: Arc<Mutex<Vec<String>>>,
    responses: Arc<Mutex<HashMap<String, (u16, Bytes)>>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    fn new() -> Self {
        let responses = Arc::new(Mutex::new(HashMap::<String, (u16, Bytes)>::new()));
        let served = responses.clone();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = requests.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let thread = std::thread::spawn(move || {
            while !stopping.load(Ordering::SeqCst) {
                let mut stream = match listener.accept() {
                    Ok((stream, _)) => stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(error) => panic!("{error}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .unwrap();
                let mut reader = BufReader::new(&stream);
                let mut request = String::new();
                loop {
                    let mut line = String::new();
                    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    request.push_str(&line);
                }
                let target = request.split_whitespace().nth(1).unwrap();
                let (status, body) = served
                    .lock()
                    .unwrap()
                    .get(target)
                    .cloned()
                    .unwrap_or_else(|| (404, "{}".into()));
                recorded.lock().unwrap().push(request);
                write!(
                    stream,
                    "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                stream.write_all(&body).unwrap();
            }
        });
        Self {
            api,
            requests,
            responses,
            stop,
            thread: Some(thread),
        }
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.take().unwrap().join().unwrap();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.thread.is_some() {
            self.stop();
        }
    }
}

fn moon(project: &Path, home: &Path) -> snapbox::cmd::Command {
    snapbox::cmd::Command::new(snapbox::cargo_bin!("moon"))
        .current_dir(project)
        .env("MOON_HOME", home)
        .env("MOON_TOOLCHAIN_ROOT", moonutil::toolchain::toolchain_root())
        .env("MOON_REGISTRY_API", "1")
        .env("MOON_DEP_CACHE", "off")
        .env("NO_PROXY", "*")
        .env("no_proxy", "*")
        .env("HTTP_PROXY", "none://")
        .env("HTTPS_PROXY", "none://")
        .env("ALL_PROXY", "none://")
        .env("http_proxy", "none://")
        .env("https_proxy", "none://")
        .env("all_proxy", "none://")
        .env_remove("MOONCAKES_REGISTRY")
        .env_remove("MOON_REGISTRY_CACHE")
        .env_remove("MOON_WORK")
}

fn configure(home: &Path, api: &str) {
    std::fs::write(
        home.join("config.json"),
        serde_json::json!({
            "api": api, "download": api, "index": home.join("nonexistent-index"),
        })
        .to_string(),
    )
    .unwrap();
}

fn build_module_archive(name: &str, version: &str) -> (Vec<u8>, String) {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("moon.mod", zip::write::FileOptions::default())
        .unwrap();
    write!(zip, "name = \"{name}\"\nversion = \"{version}\"\n").unwrap();
    let archive = zip.finish().unwrap().into_inner();
    let checksum = format!("{:x}", Sha256::digest(&archive));
    (archive, checksum)
}

fn register_release(server: &Server, name: &str, version: &str, archive: &[u8], checksum: &str) {
    let mut responses = server.responses.lock().unwrap();
    responses.insert(
        format!("/api/v0/registry/modules/{name}?version={version}"),
        (
            200,
            serde_json::json!({
                "module": name,
                "visibility": "PUBLIC",
                "version": version,
                "deps": {},
                "checksum": checksum,
            })
            .to_string()
            .into(),
        ),
    );
    responses.insert(
        format!("/user/{name}/{version}.zip"),
        (200, Bytes::copy_from_slice(archive)),
    );
}

#[test]
fn moon_add_no_cache_bypasses_warm_source_archive_cache() {
    let home = tempfile::tempdir().unwrap();
    let project_cached = tempfile::tempdir().unwrap();
    let project_fresh = tempfile::tempdir().unwrap();
    let mut server = Server::new();
    configure(home.path(), &server.api);

    let (archive, checksum) = build_module_archive("alice/shared", "0.1.0");
    register_release(&server, "alice/shared", "0.1.0", &archive, &checksum);

    // Pre-populate the local source archive cache.
    let layout = moonutil::MoonHomeLayout::new(home.path().to_owned());
    let cache_path =
        layout.registry_source_archive_path(&"alice/shared".into(), &"0.1.0".parse().unwrap());
    std::fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
    std::fs::write(&cache_path, &archive).unwrap();

    // Default `moon add` reuses the cached archive without fetching the zip.
    std::fs::write(
        project_cached.path().join("moon.mod"),
        "name = \"test/a\"\n",
    )
    .unwrap();
    let cached_out = moon(project_cached.path(), home.path())
        .args(["add", "alice/shared@0.1.0"])
        .output()
        .unwrap();
    assert!(cached_out.status.success());
    let cached_stderr = String::from_utf8_lossy(&cached_out.stderr);
    assert!(
        cached_stderr.contains("Using cached alice/shared@0.1.0"),
        "expected default add to report cache hit, got:\n{cached_stderr}"
    );
    let archive_requests_before = server
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|req| req.starts_with("GET /user/alice/shared/0.1.0.zip "))
        .count();
    assert_eq!(archive_requests_before, 0);

    // `moon add --no-cache` must bypass the cached zip and fetch from registry.
    std::fs::write(project_fresh.path().join("moon.mod"), "name = \"test/b\"\n").unwrap();
    let fresh_out = moon(project_fresh.path(), home.path())
        .args(["add", "--no-cache", "alice/shared@0.1.0"])
        .output()
        .unwrap();
    assert!(
        fresh_out.status.success(),
        "expected `moon add --no-cache` to succeed, stderr:\n{}",
        String::from_utf8_lossy(&fresh_out.stderr)
    );
    let fresh_stderr = String::from_utf8_lossy(&fresh_out.stderr);
    assert!(
        fresh_stderr.contains("Downloading alice/shared@0.1.0"),
        "expected --no-cache to download from registry, got:\n{fresh_stderr}"
    );
    assert!(
        !fresh_stderr.contains("Using cached alice/shared@0.1.0"),
        "expected --no-cache not to reuse cached archive, got:\n{fresh_stderr}"
    );
    server.stop();
    let archive_requests_after = server
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|req| req.starts_with("GET /user/alice/shared/0.1.0.zip "))
        .count();
    assert_eq!(archive_requests_after, 1);
    assert!(
        project_fresh
            .path()
            .join(".mooncakes/alice/shared/moon.mod")
            .is_file()
    );
}

#[test]
fn moon_add_no_cache_fails_when_registry_archive_missing_despite_warm_cache() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let mut server = Server::new();
    configure(home.path(), &server.api);

    let (archive, checksum) = build_module_archive("alice/shared", "0.1.0");
    // Serve metadata, but omit the archive endpoint (404) while cache is warm.
    server.responses.lock().unwrap().insert(
        "/api/v0/registry/modules/alice/shared?version=0.1.0".into(),
        (
            200,
            serde_json::json!({
                "module": "alice/shared",
                "visibility": "PUBLIC",
                "version": "0.1.0",
                "deps": {},
                "checksum": checksum,
            })
            .to_string()
            .into(),
        ),
    );
    let layout = moonutil::MoonHomeLayout::new(home.path().to_owned());
    let cache_path =
        layout.registry_source_archive_path(&"alice/shared".into(), &"0.1.0".parse().unwrap());
    std::fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
    std::fs::write(&cache_path, &archive).unwrap();

    let manifest = project.path().join("moon.mod");
    let original = "name = \"test/verify\"\n";
    std::fs::write(&manifest, original).unwrap();

    let output = moon(project.path(), home.path())
        .args(["add", "--no-cache", "alice/shared@0.1.0"])
        .output()
        .unwrap();
    server.stop();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Downloading alice/shared@0.1.0") && stderr.contains("404"),
        "expected --no-cache to attempt archive download and fail with 404, got:\n{stderr}"
    );
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), original);
}

#[test]
fn moon_add_no_cache_refuses_cached_metadata_fallback_when_registry_unavailable() {
    let home = tempfile::tempdir().unwrap();
    let project_seed = tempfile::tempdir().unwrap();
    let project_check = tempfile::tempdir().unwrap();
    let mut server = Server::new();
    configure(home.path(), &server.api);

    let (archive, checksum) = build_module_archive("alice/shared", "0.1.0");
    register_release(&server, "alice/shared", "0.1.0", &archive, &checksum);

    // Seed both metadata and archive caches.
    std::fs::write(
        project_seed.path().join("moon.mod"),
        "name = \"test/seed\"\n",
    )
    .unwrap();
    moon(project_seed.path(), home.path())
        .args(["add", "alice/shared@0.1.0"])
        .assert()
        .success();

    // Now make the registry unavailable (503).
    server.responses.lock().unwrap().insert(
        "/api/v0/registry/modules/alice/shared?version=0.1.0".into(),
        (503, "{}".into()),
    );

    let manifest = project_check.path().join("moon.mod");
    let original = "name = \"test/check\"\n";
    std::fs::write(&manifest, original).unwrap();

    let output = moon(project_check.path(), home.path())
        .args(["add", "--no-cache", "alice/shared@0.1.0"])
        .output()
        .unwrap();
    server.stop();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "expected --no-cache to fail instead of falling back to cached metadata, stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("503") && !stderr.contains("unexpected argument"),
        "expected registry 503 failure rather than fallback or CLI parse error, got:\n{stderr}"
    );
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), original);
}

#[test]
fn moon_add_no_cache_conflicts_with_no_update_and_explains_major_version_path() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("moon.mod"), "name = \"test/cli\"\n").unwrap();

    // `--no-cache` conflicts with `--no-update`.
    let conflict = moon(project.path(), home.path())
        .args(["add", "--no-cache", "--no-update", "alice/shared@0.1.0"])
        .output()
        .unwrap();
    assert!(!conflict.status.success());
    let conflict_stderr = String::from_utf8_lossy(&conflict.stderr);
    assert!(
        conflict_stderr.contains("--no-cache") && conflict_stderr.contains("--no-update"),
        "expected clap conflict diagnostic between --no-cache and --no-update, got:\n{conflict_stderr}"
    );

    // Unversioned/unsuffixed major >= 2 reports a clear module-path explanation.
    let major = moon(project.path(), home.path())
        .args(["add", "alice/shared@9.9.9"])
        .output()
        .unwrap();
    assert!(!major.status.success());
    let major_stderr = String::from_utf8_lossy(&major.stderr);
    assert!(
        major_stderr.contains("alice/shared/v9@9.9.9"),
        "expected actionable /v9 module path hint, got:\n{major_stderr}"
    );
    assert!(
        major_stderr.contains("requires a /v9 suffix"),
        "expected original suffix diagnostic in error chain, got:\n{major_stderr}"
    );
}
