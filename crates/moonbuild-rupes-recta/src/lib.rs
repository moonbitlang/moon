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

/*!
    Rupes Recta is the new build graph generator for MoonBuild.

    ## Quickstart

    Dependency and script preparation live in `moonbuild::prepare`, and build
    orchestration lives in `moonbuild::compile`. RR consumes synchronized
    modules and exposes the individual compilation stages:

    - [`resolve`] discovers packages in supplied modules as [`DiscoveredProject`], then
      resolves the requested target backends. [`resolve::PackageResolution`] retains
      domain warnings and their declaration context on success and failure. Only
      a successful attempt produces a [`ResolvedProject`] with complete
      [`pkg_solve::PackageRelations`] for each requested backend.

    - [`build_plan`] converts requested artifacts into a semantic Build Plan.
      After orchestration prepares the required external inputs, [`build_lower`]
      produces an [`execution_plan::ExecutionPlan`] with concrete actions and
      declared outputs. Both stages borrow the same [`CompileConfig`].

    Of all intents of the user, one is so different from the rest: `moon fmt`.
    The formatter only needs the list of files to run, regardless of whether the
    project is compilable or not. Thus, it's worth its own module at [`fmt`]
    which bypasses the rest of the pipeline below.

    ## Design

    The overall design of Rupes Recta is very similar to that of Rust's build
    system, [Cargo](https://docs.rs/cargo/latest/cargo/), although it is
    designed independently without referencing much from it.

    The modules within this project aim to be implemented under the
    [*Single-responsibility
    Principle*](https://en.wikipedia.org/wiki/Single-responsibility_principle).
    Each module should perform one and only one step within the build program,
    and different steps of building should be done separately instead of being
    coupled together within one step.

    The rough steps (with Rupes Recta) of building a MoonBit program are:

    1. Read the local registry index (usually populated from `mooncakes.io`
       by `moon update`) and resolve the *module* dependency graph
       (`moonbuild::prepare` delegates module resolution to `mooncake`).
    2. Synchronize the required dependency sources through `mooncake` before
       entering RR. RR does not depend on the registry or downloader.
    3. Discover packages within modules ([`crate::discover`]). This is different
       from many package managers -- the package distribution unit ("module")
       is different from the compile unit ("package").
    4. Select the build configuration and resolve its active *package*
       dependency graph ([`crate::pkg_solve`]).
    5. Get the list of top-level build actions from user input.
    6. From this list of requested artifacts, resolve the semantic build graph
       ([`crate::build_plan`]).
    7. Lower the semantic graph into a concrete, executor-neutral action and
       output graph ([`crate::execution_plan`], via [`crate::build_lower`]).
    8. Return the Execution Plan to the caller. `moonbuild` owns execution,
       incremental state, and diagnostic collection; CLI dry-run consumes the
       plan directly.

    Additional information about the build process, project layout, special
    cases, and random quirks of build systems can be found in the repository's
    documentation, at `/docs/dev/reference`.

    ## Logging

    This crate uses the `log` crate for structured logging. Enable logging to see
    detailed information about the build process:

    - `info` level: High-level progress and completion messages
    - `debug` level: Detailed operation information, counts, and intermediate results
    - `trace` level: Very detailed information about individual operations

    Initialize a logger (such as `env_logger`) to see these messages.

    ## Maintainers

    Except for code the [`discover`] module, **no** file I/O operation should be
    done in this crate.
*/

#![warn(clippy::unwrap_used)] // We prefer clear panic messages

pub mod build_lower;
pub mod build_plan;
pub mod discover;
pub mod execution_plan;
pub mod model;
pub mod pkg_name;
pub mod pkg_solve;

// High-level actions
mod compile;
pub mod resolve;
pub mod target_layout;

// Formatter
pub mod fmt;

// Random utilities
pub mod all_pkgs;
pub mod cond_comp;
pub mod intent;
pub mod metadata;
pub mod prebuild;
mod special_cases;
pub mod util;

// Reexports
pub use compile::{BuildConfiguration, CompileConfig, RunMode};
pub use resolve::{DiscoveredProject, DiscoveryConfig, ResolvedProject, discover_synced_project};
