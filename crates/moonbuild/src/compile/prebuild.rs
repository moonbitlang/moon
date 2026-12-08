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

//! Compile and run module-level configuration scripts before native planning.

use std::{
    collections::HashMap,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use anyhow::{Context, anyhow};
use log::warn;
use moonbuild_rupes_recta::{
    CompileConfig, ResolvedProject,
    prebuild::{LinkConfig, ModulePrebuildOutput, PrebuildOutput, RerunIfKind},
};
use moonutil::{
    constants::{MOON_MOD, MOON_MOD_JSON},
    manifest::preferred_manifest_in_dir,
    module_name::ModuleName,
    project::SourceTargetDirs,
    user_log::UserLog,
};
use serde::{Deserialize, Serialize};
use tracing::instrument;

use super::build_standalone_wasm;

/// Represents the environment a build script receives
#[derive(Serialize)]
struct BuildScriptEnvironment {
    env: HashMap<String, String>,
    paths: Paths,
}

#[derive(Serialize)]
struct Paths {
    /// The directory containing the current module, i.e. the parent directory
    /// of its module manifest.
    module_root: String,
    /// The directory that the build script can write to. This directory resides
    /// within the `target` directory of the project building this module.
    out_dir: String,
}

#[derive(Deserialize, Debug)]
struct BuildScriptOutput {
    /// Rerun conditions. **DOES NOT WORK NOW**
    #[serde(default)]
    rerun_if: Vec<RerunIfKind>,
    // TODO: How much of these vars are useful? We don't fetch link flags from
    // here any more. However, they might still be useful for future
    // match-replace in code.
    // TODO: what about array-like vars? like commandline args
    #[serde(default)]
    vars: HashMap<String, String>,
    #[serde(default)]
    /// Configurations to linking
    link_configs: Vec<LinkConfig>,
}

#[instrument(skip_all)]
pub(super) fn run_prebuild_config(
    resolved_project: &ResolvedProject,
    cx: &CompileConfig,
    jobs: usize,
    frozen: bool,
    user_log: &UserLog,
) -> anyhow::Result<PrebuildOutput> {
    let environment: HashMap<String, String> = std::env::vars().collect();
    let build_dir = cx
        .artifact_paths()
        .target_layout()
        .artifact_root()
        .join("prebuild");
    let mut output = PrebuildOutput::default();
    for (m, _) in resolved_project.module_graph.all_modules_and_id() {
        let m_info = resolved_project.module_info(m);
        let m_dir = resolved_project
            .module_dirs
            .get(m)
            .expect("module not found");
        if m_info.__moonbit_unstable_prebuild.is_none() {
            continue;
        }
        // Keep generated files in caller-owned storage, separated by module and
        // the build configuration selected by the existing target layout.
        let module_hash = blake3::hash(m_dir.as_os_str().as_encoded_bytes()).to_hex();
        let out_dir = build_dir.join(module_hash.as_str());
        std::fs::create_dir_all(&out_dir).with_context(|| {
            format!(
                "failed to create prebuild output directory `{}`",
                out_dir.display()
            )
        })?;
        let input = BuildScriptEnvironment {
            env: environment.clone(),
            paths: Paths {
                module_root: m_dir.to_string_lossy().into_owned(),
                out_dir: out_dir.to_string_lossy().into_owned(),
            },
        };
        let script_output =
            run_build_script_for_module(resolved_project, m, input, cx, jobs, frozen, user_log)
                .with_context(|| {
                    format!("Failed to run prebuild script for module {}", m_info.name)
                })?;

        // Insert module-level configs
        let module_output = ModulePrebuildOutput {
            rerun_if: script_output.rerun_if,
            vars: script_output.vars,
        };
        output.module_outputs.insert(m, module_output);

        // Insert package-level configs
        let module_name = &m_info.name;
        let packages = resolved_project
            .pkg_dirs
            .packages_for_module(m)
            .expect("module has no packages");
        for cfg in script_output.link_configs {
            // Find the package ID from its name
            let stripped_pkg_name = cfg
                .package
                .strip_prefix(module_name.as_str())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "Link config package name {} does not start with module name {}, cannot apply config to an external package",
                        cfg.package,
                        module_name
                    )
                })?
                .trim_start_matches('/');
            let pkg_id = *packages.get(stripped_pkg_name).ok_or_else(|| {
                anyhow::anyhow!(
                    "Link config package name {} does not match any package in module {}",
                    cfg.package,
                    module_name
                )
            })?;
            output.package_configs.insert(pkg_id, cfg);
        }
    }
    Ok(output)
}

fn run_script_cmd(
    prebuild: &str,
    m: &ModuleName,
    dir: &Path,
    target_dir: &Path,
    frozen: bool,
    sources: Option<&moonutil::diagnostic::ManifestSources>,
    user_log: &UserLog,
) -> anyhow::Result<Command> {
    if prebuild.ends_with(".js") || prebuild.ends_with(".cjs") || prebuild.ends_with(".mjs") {
        let Some(node) = moonutil::toolchain::BINARIES.node.as_ref() else {
            anyhow::bail!(
                "Running prebuild script for module {} needs `node` executable in PATH",
                m
            )
        };
        let mut cmd = Command::new(node);
        cmd.arg("--").arg(prebuild);
        Ok(cmd)
    } else if prebuild.ends_with(".py") {
        let Some(py) = moonutil::toolchain::BINARIES.python.as_ref() else {
            anyhow::bail!(
                "Running prebuild script for module {} needs `python` or `python3` executable in PATH",
                m
            )
        };
        let mut cmd = Command::new(py);
        cmd.arg("--").arg(prebuild);
        Ok(cmd)
    } else if prebuild.ends_with(".mbtx") {
        let script = dunce::canonicalize(dir.join(prebuild))
            .with_context(|| format!("failed to resolve prebuild script `{prebuild}`"))?;
        // Each script gets stable build storage owned by the caller, even when
        // its source belongs to an immutable, shared registry dependency.
        let script_id = blake3::hash(script.as_os_str().as_encoded_bytes()).to_hex();
        let dirs = SourceTargetDirs {
            cwd: None,
            target_dir: Some(target_dir.join("prebuild").join(script_id.as_str())),
        }
        .single_file_package_dirs(dir.join(prebuild))?;
        let built = build_standalone_wasm(dirs, frozen, false, sources, user_log)?;
        let mut cmd = Command::new(dunce::simplified(&moonutil::toolchain::BINARIES.moonrun));
        if let Some(policy) = &built.policy_source {
            cmd.arg("--policy").arg(dunce::simplified(policy));
        }
        cmd.arg(dunce::simplified(&built.executable)).arg("--");
        Ok(cmd)
    } else {
        Err(anyhow!(
            "Unknown extension for build script `{}` of module {}.
                Currently allowed:
                  (running with node) .js, .cjs, .mjs
                  (running with python) .py
                  (compiled to wasm and running with moonrun) .mbtx",
            prebuild,
            m
        ))
    }
}

fn run_build_script_for_module(
    project: &ResolvedProject,
    module_id: moonutil::resolution::ModuleId,
    input: BuildScriptEnvironment,
    cx: &CompileConfig,
    jobs: usize,
    frozen: bool,
    user_log: &UserLog,
) -> Result<BuildScriptOutput, anyhow::Error> {
    let prebuild = project
        .module_info(module_id)
        .__moonbit_unstable_prebuild
        .as_deref()
        .expect("prebuild invocation requires a module build script");
    // TODO: This executes arbitrary scripts. It's essentially the same as
    // `build.rs` -- the user must check for the safeness of the build script
    // themselves.
    warn!(
        "Running external prebuild config at `{}`. The script can execute arbitrary code.",
        prebuild
    );
    let module = project.module_graph.module_source(module_id);
    let dir = project
        .module_dirs
        .get(module_id)
        .expect("resolved module has a directory");
    let (manifest_path, _) = preferred_manifest_in_dir(dir, MOON_MOD, MOON_MOD_JSON)
        .with_context(|| format!("failed to locate module manifest for `{module}`"))?;
    let target_dir = cx.artifact_paths().target_layout().target_base_dir();
    let mut cmd = run_script_cmd(
        prebuild,
        module.name(),
        dir,
        target_dir,
        frozen,
        project.pkg_dirs.manifest_sources.as_ref(),
        user_log,
    )?;
    let mut cmd = cmd
        .current_dir(dir)
        .envs(&input.env)
        .env("MOON_MOD", manifest_path)
        .env("MOON_BUILD_DIR", &input.paths.out_dir)
        .env("MOON_HOST_OS", std::env::consts::OS)
        .env("MOON_HOST_ARCH", std::env::consts::ARCH)
        .env("MOON_BACKEND", cx.configuration().backend.to_flag())
        .env("MOON_PROFILE", cx.configuration().profile.as_str())
        .env("MOON_JOBS", jobs.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .with_context(|| {
            format!("failed to spawn prebuild script `{prebuild}` for module `{module}`")
        })?;
    // TODO(1.0): After the deprecation window, remove the stdin JSON pipe, writer
    // thread and input serialization. Scripts use MOON_* environment variables;
    // stdout JSON remains the output protocol.
    let stdin = cmd.stdin.take().expect("Didn't get stdin");
    let join = std::thread::spawn(move || {
        let mut stdin = stdin;
        let input = serde_json::to_string(&input).expect("failed to serialize input");
        let _ = stdin.write_all(input.as_bytes());
    });
    let output = cmd.wait_with_output().with_context(|| {
        format!("failed to run prebuild script `{prebuild}` for module `{module}`")
    })?;
    join.join().map_err(|_| {
        anyhow::anyhow!(
            "failed to join prebuild script `{}` for module `{}`",
            prebuild,
            module,
        )
    })?;
    if !output.status.success() {
        anyhow::bail!(
            "prebuild script `{}` for module `{}` failed",
            prebuild,
            module
        );
    }
    let output =
        serde_json::from_slice::<BuildScriptOutput>(&output.stdout).with_context(|| {
            format!("failed to deserialize prebuild script `{prebuild}` for module `{module}`")
        })?;

    Ok(output)
}
