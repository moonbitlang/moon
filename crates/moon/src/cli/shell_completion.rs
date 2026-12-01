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

use super::MoonBuildCli;
use crate::cli::UniversalFlags;
use crate::run::{ExecutionMode, command_for};
use clap::{Arg, ArgAction, Command, CommandFactory, ValueHint};
use clap_complete::{Shell, generate};
use serde::Deserialize;
use std::io::{self, Write};

/// Generate shell completion for bash/elvish/fish/pwsh/zsh to stdout
#[derive(Debug, clap::Parser)]
#[clap(after_help = r#"
Discussion:
    Enable tab completion for Bash, Elvish, Fish, Zsh, or PowerShell
    The script is output on `stdout`, allowing one to re-direct the
    output to the file of their choosing. Where you place the file
    will depend on which shell, and which operating system you are
    using. Your particular configuration may also determine where
    these scripts need to be placed.

    The completion scripts won't update itself, so you may need to
    periodically run this command to get the latest completions.
    Or you may put `eval "$(moon shell-completion --shell <SHELL>)"`
    in your shell's rc file to always load newest completions on startup.
    Although it's considered not as efficient as having the completions
    script installed.

    Here are some common set ups for the three supported shells under
    Unix and similar operating systems (such as GNU/Linux).

    Bash:

    Completion files are commonly stored in `/etc/bash_completion.d/` for
    system-wide commands, but can be stored in
    `~/.local/share/bash-completion/completions` for user-specific commands.
    Run the command:

        $ mkdir -p ~/.local/share/bash-completion/completions
        $ moon shell-completion --shell bash >> ~/.local/share/bash-completion/completions/moon

    This installs the completion script. You may have to log out and
    log back in to your shell session for the changes to take effect.

    Bash (macOS/Homebrew):

    Homebrew stores bash completion files within the Homebrew directory.
    With the `bash-completion` brew formula installed, run the command:

        $ mkdir -p $(brew --prefix)/etc/bash_completion.d
        $ moon shell-completion --shell bash > $(brew --prefix)/etc/bash_completion.d/moon.bash-completion

    Fish:

    Fish completion files are commonly stored in
    `$HOME/.config/fish/completions`. Run the command:

        $ mkdir -p ~/.config/fish/completions
        $ moon shell-completion --shell fish > ~/.config/fish/completions/moon.fish

    This installs the completion script. You may have to log out and
    log back in to your shell session for the changes to take effect.

    Elvish:

    Elvish completions are commonly stored in a single `completers` module.
    A typical module search path is `~/.config/elvish/lib`, and
    running the command:

        $ moon shell-completion --shell elvish >> ~/.config/elvish/lib/completers.elv
    
    will install the completions script. Note that use `>>` (append) 
    instead of `>` (overwrite) to prevent overwriting the existing completions 
    for other commands. Then prepend your rc.elv with:

        `use completers`
    
    to load the `completers` module and enable completions.

    Zsh:

    ZSH completions are commonly stored in any directory listed in
    your `$fpath` variable. To use these completions, you must either
    add the generated script to one of those directories, or add your
    own to this list.

    Adding a custom directory is often the safest bet if you are
    unsure of which directory to use. First create the directory; for
    this example we'll create a hidden directory inside our `$HOME`
    directory:

        $ mkdir ~/.zfunc

    Then add the following lines to your `.zshrc` just before
    `compinit`:

        fpath+=~/.zfunc

    Now you can install the completions script using the following
    command:

        $ moon shell-completion --shell zsh > ~/.zfunc/_moon

    You must then open a new zsh session, or simply run

        $ . ~/.zshrc

    for the new completions to take effect.

    Custom locations:

    Alternatively, you could save these files to the place of your
    choosing, such as a custom directory inside your $HOME. Doing so
    will require you to add the proper directives, such as `source`ing
    inside your login script. Consult your shells documentation for
    how to add such directives.

    PowerShell:

    The powershell completion scripts require PowerShell v5.0+ (which
    comes with Windows 10, but can be downloaded separately for windows 7
    or 8.1).

    First, check if a profile has already been set

        PS C:\> Test-Path $profile

    If the above command returns `False` run the following

        PS C:\> New-Item -path $profile -type file -force

    Now open the file provided by `$profile` (if you used the
    `New-Item` command it will be
    `${env:USERPROFILE}\Documents\WindowsPowerShell\Microsoft.PowerShell_profile.ps1`

    Next, we either save the completions file into our profile, or
    into a separate file and source it inside our profile. To save the
    completions into our profile simply use

        PS C:\> moon shell-completion --shell powershell >>
        ${env:USERPROFILE}\Documents\WindowsPowerShell\Microsoft.PowerShell_profile.ps1

    This discussion is taken from `rustup completions` command with some changes.
"#)]
pub(super) struct ShellCompSubCommand {
    /// The shell to generate completion for
    #[clap(value_enum, long, ignore_case = true, value_parser = clap::builder::EnumValueParser::<Shell>::new(), default_value_t = Shell::from_env().unwrap_or(Shell::Bash), value_name = "SHELL")]
    pub shell: Shell,
}

pub(super) fn gen_shellcomp(cli: &UniversalFlags, cmd: ShellCompSubCommand) -> anyhow::Result<i32> {
    if cli.dry_run {
        anyhow::bail!("this command has no side effects, dry run is not needed.")
    }
    generate_shell_completion(cmd.shell, io::stdout(), read_new_completion());
    Ok(0)
}

fn generate_shell_completion(shell: Shell, mut writer: impl Write, new: Option<NewCompletionSpec>) {
    let mut moon = adjust_shell_completion_command(MoonBuildCli::command());
    if let Some(spec) = new {
        moon = moon.mut_subcommand("new", |cmd| spec.into_command(cmd));
    }
    generate(shell, &mut moon, "moon", &mut writer);
}

#[derive(Deserialize)]
struct NewCompletionSpec {
    version: String,
    destination: String,
    options: Vec<NewCompletionOption>,
}

#[derive(Deserialize)]
struct NewCompletionOption {
    long: String,
    short: Option<char>,
    about: String,
    value: CompletionValue,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum CompletionValue {
    Flag,
    Text,
    Directory,
}

impl NewCompletionSpec {
    fn into_command(self, original: Command) -> Command {
        let mut cmd = Command::new(original.get_name().to_owned())
            .about(original.get_about().cloned().unwrap_or_default())
            .version(self.version)
            .arg(
                Arg::new(self.destination)
                    .required(true)
                    .value_hint(ValueHint::DirPath),
            );
        for option in self.options {
            let arg = Arg::new(option.long.clone())
                .long(option.long)
                .help(option.about);
            let mut arg = match option.value {
                CompletionValue::Flag => arg.action(ArgAction::SetTrue),
                CompletionValue::Text => arg.value_hint(ValueHint::Other),
                CompletionValue::Directory => arg.value_hint(ValueHint::DirPath),
            };
            if let Some(short) = option.short {
                arg = arg.short(short);
            }
            cmd = cmd.arg(arg);
        }
        cmd
    }
}

// Completion metadata is optional. Older SDKs may lack the generator or reject
// the query; the rest of Moon's completion script is still useful in that case.
fn read_new_completion() -> Option<NewCompletionSpec> {
    let generator = super::new::generator_path();
    if !generator.is_file() {
        return None;
    }
    let output = command_for(ExecutionMode::MoonRun, &generator, None)
        .arg("--completion-spec")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

fn adjust_shell_completion_command(cmd: Command) -> Command {
    // Clap global args are inherited by all subcommands and can't be disabled
    // per-subcommand. Opaque delegates own all arguments after their name, so
    // reattach globals as regular args only to commands that interpret them.
    let cmd = add_ide_completion(cmd);

    let common_args = collect_global_args(&cmd);
    let mut cmd = strip_all_globals(cmd);
    for subcmd in cmd.get_subcommands_mut() {
        if matches!(subcmd.get_name(), "ide" | "new" | "testcli") {
            continue;
        }
        *subcmd = add_common_args_recursive(subcmd.clone(), &common_args);
    }
    cmd
}

fn add_ide_completion(mut cmd: Command) -> Command {
    let loc_arg = Arg::new("loc").long("loc").value_name("LOC");

    let ide_cmd = Command::new("ide")
        .about("IDE utilities")
        .disable_help_subcommand(true)
        .subcommand(
            Command::new("peek-def")
                .about("Peek Definition of a symbol")
                .arg(loc_arg.clone()),
        )
        .subcommand(
            Command::new("find-references")
                .about("Find references of a symbol")
                .arg(loc_arg.clone()),
        )
        .subcommand(
            Command::new("rename")
                .about("Rename a symbol")
                .arg(loc_arg.clone()),
        )
        .subcommand(
            Command::new("hover")
                .about("Show hover information of a symbol")
                .arg(loc_arg),
        )
        .subcommand(Command::new("outline").about("Show outline of specified path"))
        .subcommand(Command::new("analyze").about("Show public API usage of a package or module"))
        .subcommand(Command::new("doc").about("Show documentation of a symbol"));

    cmd = cmd.subcommand(ide_cmd);
    cmd
}

fn collect_global_args(cmd: &Command) -> Vec<Arg> {
    cmd.get_arguments()
        .filter(|arg| arg.is_global_set())
        .cloned()
        .collect()
}

fn strip_all_globals(cmd: Command) -> Command {
    cmd.mut_args(|arg| {
        if arg.is_global_set() {
            arg.global(false)
        } else {
            arg
        }
    })
}

fn add_common_args_recursive(mut cmd: Command, common_args: &[Arg]) -> Command {
    for arg in common_args {
        cmd = cmd.arg(arg.clone().global(false));
    }
    for subcmd in cmd.get_subcommands_mut() {
        *subcmd = add_common_args_recursive(subcmd.clone(), common_args);
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn testcli_completion_does_not_offer_moon_global_options() {
        let mut command = adjust_shell_completion_command(MoonBuildCli::command());
        command.build();
        let testcli = command.find_subcommand("testcli").unwrap();
        let build = command.find_subcommand("build").unwrap();
        for global in collect_global_args(&MoonBuildCli::command()) {
            assert!(
                testcli
                    .get_arguments()
                    .all(|arg| arg.get_id() != global.get_id())
            );
            assert!(
                build
                    .get_arguments()
                    .any(|arg| arg.get_id() == global.get_id())
            );
        }
    }

    fn render_shell_completion(shell: Shell) -> String {
        let mut output = Vec::new();
        generate_shell_completion(shell, &mut output, None);
        String::from_utf8(output).expect("shell completion should be valid UTF-8")
    }

    #[test]
    fn other_supported_shells_render_completion() {
        // Bash, PowerShell, and Zsh are exercised by their native shells in CI.
        for shell in [Shell::Elvish, Shell::Fish] {
            let completion = render_shell_completion(shell);
            assert!(
                !completion.trim().is_empty(),
                "{shell:?} completion should not be empty"
            );
        }
    }
}
