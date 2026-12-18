#!/usr/bin/env zsh
# moon: The build system and package manager for MoonBit.
# Copyright (C) 2026 International Digital Economy Academy
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#     http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND,
# either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.
#
# For inquiries, you can contact us via e-mail at jichuruanjian@idea.edu.cn.

set -eu

readonly moon_bin=${1:?Usage: zsh.zsh <moon-binary>}
readonly completion_dir=$(mktemp -d)
readonly prompt='MOON-COMPLETION> '

cleanup() {
  zpty -d moon-completion 2>/dev/null || true
  rm -rf -- "$completion_dir"
}
trap cleanup EXIT

"$moon_bin" shell-completion --shell zsh >"$completion_dir/_moon"

zmodload zsh/zpty
zpty -b moon-completion zsh -f
zpty -w moon-completion \
  "PS1='$prompt'; fpath=(${(q)completion_dir} \$fpath); autoload -Uz compinit; compinit -d ${(q)completion_dir}/.zcompdump; bindkey '^I' complete-word"

read_until() {
  local expected=$1
  local chunk
  local attempt
  REPLY=

  for attempt in {1..100}; do
    while zpty -r moon-completion chunk; do
      REPLY+=$chunk
      if [[ $REPLY == *$expected* ]]; then
        return
      fi
    done
    sleep 0.05
  done

  print -u2 -r -- "timed out waiting for '$expected' in:"
  print -u2 -r -- "$REPLY"
  return 1
}

drain_until_quiet() {
  local chunk
  local attempt
  local quiet_polls=0

  for attempt in {1..100}; do
    if zpty -r moon-completion chunk; then
      REPLY+=$chunk
      quiet_polls=0
      continue
    fi

    quiet_polls=$((quiet_polls + 1))
    if ((quiet_polls == 3)); then
      return
    fi
    sleep 0.05
  done

  print -u2 -r -- 'completion output did not settle'
  return 1
}

read_until "$prompt"

complete_moon() {
  local line=$1
  local expected=$2

  zpty -w -n moon-completion "${line}"$'\t\t'
  read_until "$expected"
  drain_until_quiet
  local completions=$REPLY

  zpty -w -n moon-completion $'\003'
  read_until "$prompt"
  REPLY+=$completions
}

assert_contains() {
  local completions=$1
  local expected=$2
  if [[ $completions != *$expected* ]]; then
    print -u2 -r -- "missing completion '$expected' in:"
    print -u2 -r -- "$completions"
    return 1
  fi
}

assert_not_contains() {
  local completions=$1
  local unexpected=$2
  if [[ $completions == *$unexpected* ]]; then
    print -u2 -r -- "unexpected completion '$unexpected' in:"
    print -u2 -r -- "$completions"
    return 1
  fi
}

complete_moon 'moon ide ' peek-def
ide_completions=$REPLY
for command in peek-def find-references rename hover outline analyze doc; do
  assert_contains "$ide_completions" "$command"
done
assert_not_contains "$ide_completions" --verbose

complete_moon 'moon tool em' embed
tool_completions=$REPLY
assert_contains "$tool_completions" embed

complete_moon 'moon build --ver' --verbose
build_completions=$REPLY
assert_contains "$build_completions" --verbose

complete_moon 'moon testc' testcli
assert_contains "$REPLY" testcli

for subcommand in testcli new; do
  complete_moon "moon $subcommand --" --help
  for option in --verbose --quiet --trace --dry-run --target-dir; do
    assert_not_contains "$REPLY" "$option"
  done
done
