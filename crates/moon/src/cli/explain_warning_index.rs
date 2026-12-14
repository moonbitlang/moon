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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WarningEntry {
    pub(super) mnemonic: &'static str,
    pub(super) description: &'static str,
    pub(super) id: u16,
}

impl WarningEntry {
    pub(super) fn render_markdown(&self) -> String {
        format!(
            r#"# E{id:04}

Warning name: `{mnemonic}`

{description}"#,
            id = self.id,
            mnemonic = self.mnemonic,
            description = self.description,
        )
    }
}

// Snapshot generated from `moonc check -warn-help` on 2026-12-14.
// Update this file manually when the compiler's warning table changes.
const WARNING_ENTRIES: &[WarningEntry] = &[
    WarningEntry {
        mnemonic: "unused_value",
        description: "Unused variable or function.",
        id: 1,
    },
    WarningEntry {
        mnemonic: "unused_value",
        description: "Unused variable.",
        id: 2,
    },
    WarningEntry {
        mnemonic: "unused_type_declaration",
        description: "Unused type declaration.",
        id: 3,
    },
    WarningEntry {
        mnemonic: "missing_priv",
        description: "Unused abstract type.",
        id: 4,
    },
    WarningEntry {
        mnemonic: "unused_type_variable",
        description: "Unused type variable.",
        id: 5,
    },
    WarningEntry {
        mnemonic: "unused_constructor",
        description: "Unused constructor.",
        id: 6,
    },
    WarningEntry {
        mnemonic: "unused_field",
        description: "Unused field or constructor argument.",
        id: 7,
    },
    WarningEntry {
        mnemonic: "redundant_modifier",
        description: "Redundant modifier.",
        id: 8,
    },
    WarningEntry {
        mnemonic: "struct_never_constructed",
        description: "Struct never constructed.",
        id: 9,
    },
    WarningEntry {
        mnemonic: "unused_pattern",
        description: "Unused pattern.",
        id: 10,
    },
    WarningEntry {
        mnemonic: "partial_match",
        description: "Partial pattern matching.",
        id: 11,
    },
    WarningEntry {
        mnemonic: "unreachable_code",
        description: "Unreachable code.",
        id: 12,
    },
    WarningEntry {
        mnemonic: "unresolved_type_variable",
        description: "Unresolved type variable.",
        id: 13,
    },
    WarningEntry {
        mnemonic: "alert or alert_<category>",
        description: "All alerts or alerts with specific category.",
        id: 14,
    },
    WarningEntry {
        mnemonic: "unused_mut",
        description: "Unused mutability.",
        id: 15,
    },
    WarningEntry {
        mnemonic: "parser_inconsistency",
        description: "Parser inconsistency check.",
        id: 16,
    },
    WarningEntry {
        mnemonic: "ambiguous_loop_argument",
        description: "Ambiguous usage of loop argument.",
        id: 17,
    },
    WarningEntry {
        mnemonic: "useless_loop",
        description: "Useless loop expression.",
        id: 18,
    },
    WarningEntry {
        mnemonic: "deprecated",
        description: "Deprecated API usage.",
        id: 20,
    },
    WarningEntry {
        mnemonic: "missing_pattern_arguments",
        description: "Some arguments of constructor are omitted in pattern.",
        id: 21,
    },
    WarningEntry {
        mnemonic: "ambiguous_block",
        description: "Ambiguous block.",
        id: 22,
    },
    WarningEntry {
        mnemonic: "unused_try",
        description: "Useless try expression.",
        id: 23,
    },
    WarningEntry {
        mnemonic: "unused_error_type",
        description: "Useless error type.",
        id: 24,
    },
    WarningEntry {
        mnemonic: "test_unqualified_package",
        description: "Using implicitly imported API in test.",
        id: 25,
    },
    WarningEntry {
        mnemonic: "unused_catch_all",
        description: "Useless catch all.",
        id: 26,
    },
    WarningEntry {
        mnemonic: "deprecated_syntax",
        description: "Deprecated syntax.",
        id: 27,
    },
    WarningEntry {
        mnemonic: "todo",
        description: "Todo",
        id: 28,
    },
    WarningEntry {
        mnemonic: "unused_package",
        description: "Unused package.",
        id: 29,
    },
    WarningEntry {
        mnemonic: "missing_package_alias",
        description: "Empty package alias.",
        id: 30,
    },
    WarningEntry {
        mnemonic: "unused_optional_argument",
        description: "Optional argument never supplied.",
        id: 31,
    },
    WarningEntry {
        mnemonic: "unused_default_value",
        description: "Default value of optional argument never used.",
        id: 32,
    },
    WarningEntry {
        mnemonic: "text_segment_excceed",
        description: "Text segment exceed the line or column limits.",
        id: 33,
    },
    WarningEntry {
        mnemonic: "implicit_use_builtin",
        description: "Implicit use of definitions from `moonbitlang/core/builtin`.",
        id: 34,
    },
    WarningEntry {
        mnemonic: "reserved_keyword",
        description: "Reserved keyword.",
        id: 35,
    },
    WarningEntry {
        mnemonic: "block_label_shadowing",
        description: "Block label shadows another label.",
        id: 36,
    },
    WarningEntry {
        mnemonic: "unused_block_label",
        description: "Unused block label.",
        id: 37,
    },
    WarningEntry {
        mnemonic: "missing_invariant",
        description: "For-loop is missing an invariant.",
        id: 38,
    },
    WarningEntry {
        mnemonic: "missing_reasoning",
        description: "For-loop is missing a proof_reasoning.",
        id: 39,
    },
    WarningEntry {
        mnemonic: "multiline_string_escape",
        description: "Deprecated escape sequence in multiline string.",
        id: 40,
    },
    WarningEntry {
        mnemonic: "missing_rest_mark",
        description: "Missing `..` in map pattern.",
        id: 41,
    },
    WarningEntry {
        mnemonic: "invalid_attribute",
        description: "Invalid attribute.",
        id: 42,
    },
    WarningEntry {
        mnemonic: "unused_attribute",
        description: "Unused attribute.",
        id: 43,
    },
    WarningEntry {
        mnemonic: "invalid_inline_wasm",
        description: "Invalid inline-wasm.",
        id: 44,
    },
    WarningEntry {
        mnemonic: "unused_rest_mark",
        description: "Useless `..` in pattern",
        id: 46,
    },
    WarningEntry {
        mnemonic: "missing_definition",
        description: "Unused pub definition because it does not exist in mbti file.",
        id: 49,
    },
    WarningEntry {
        mnemonic: "method_shadowing",
        description: "Local method shadows upstream method",
        id: 50,
    },
    WarningEntry {
        mnemonic: "ambiguous_precedence",
        description: "Ambiguous operator precedence",
        id: 51,
    },
    WarningEntry {
        mnemonic: "unused_loop_variable",
        description: "Loop variable not updated in loop",
        id: 52,
    },
    WarningEntry {
        mnemonic: "unused_trait_bound",
        description: "Unused trait bound",
        id: 53,
    },
    WarningEntry {
        mnemonic: "ambiguous_range_direction",
        description: "Ambiguous looping direction for range e1..=e2",
        id: 54,
    },
    WarningEntry {
        mnemonic: "unannotated_ffi",
        description: "Unannotated FFI param type",
        id: 55,
    },
    WarningEntry {
        mnemonic: "missing_pattern_field",
        description: "Missing field in struct pattern",
        id: 56,
    },
    WarningEntry {
        mnemonic: "missing_pattern_payload",
        description: "Constructor pattern expect payload",
        id: 57,
    },
    WarningEntry {
        mnemonic: "unaligned_byte_access",
        description: "Unaligned byte access in bits pattern",
        id: 59,
    },
    WarningEntry {
        mnemonic: "unused_struct_update",
        description: "Unused struct update",
        id: 60,
    },
    WarningEntry {
        mnemonic: "duplicate_test",
        description: "Duplicate test name",
        id: 61,
    },
    WarningEntry {
        mnemonic: "invalid_cascade",
        description: "Calling method with non-unit return type via `..`",
        id: 62,
    },
    WarningEntry {
        mnemonic: "syntax_lint",
        description: "Syntax lint warning",
        id: 63,
    },
    WarningEntry {
        mnemonic: "unannotated_toplevel_array",
        description: "Unannotated toplevel array",
        id: 64,
    },
    WarningEntry {
        mnemonic: "prefer_readonly_array",
        description: "Suggest ReadOnlyArray for read-only array literal",
        id: 65,
    },
    WarningEntry {
        mnemonic: "prefer_fixed_array",
        description: "Suggest FixedArray for mutated array literal",
        id: 66,
    },
    WarningEntry {
        mnemonic: "unused_async",
        description: "Useless `async` annotation",
        id: 67,
    },
    WarningEntry {
        mnemonic: "declaration_unimplemented",
        description: "Declaration is unimplemented",
        id: 68,
    },
    WarningEntry {
        mnemonic: "declaration_implemented",
        description: "Declaration is already implemented",
        id: 69,
    },
    WarningEntry {
        mnemonic: "deprecated_for_in_method",
        description: "using `iterator()` method for `for .. in` loop.",
        id: 70,
    },
    WarningEntry {
        mnemonic: "core_package_not_imported",
        description: "Packages in `moonbitlang/core` need to be explicitly imported.",
        id: 71,
    },
    WarningEntry {
        mnemonic: "unqualified_local_using",
        description: "unqualified local using",
        id: 72,
    },
    WarningEntry {
        mnemonic: "unnecessary_annotation",
        description: "unnecessary type annotation",
        id: 73,
    },
    WarningEntry {
        mnemonic: "missing_doc",
        description: "Missing documentation for public definition",
        id: 74,
    },
    WarningEntry {
        mnemonic: "unnecessary_view_op",
        description: "Unnecessary `[:]` view operator",
        id: 75,
    },
    WarningEntry {
        mnemonic: "result_error_return",
        description: "Using `Result[T, E]` where `E` is an error type.",
        id: 78,
    },
    WarningEntry {
        mnemonic: "implicit_impl_as_method",
        description: "`impl` implicitly promoted as method",
        id: 79,
    },
    WarningEntry {
        mnemonic: "regex_match_missing_before",
        description: "Missing `before` binding in `regex match`.",
        id: 80,
    },
    WarningEntry {
        mnemonic: "regex_match_missing_after",
        description: "Missing `after` binding in `regex match`.",
        id: 81,
    },
    WarningEntry {
        mnemonic: "ambiguous_braces",
        description: "Ambiguous `{}` braces.",
        id: 82,
    },
    WarningEntry {
        mnemonic: "type_param_method",
        description: "Calling method of type parameter in a deprecated way.",
        id: 83,
    },
    WarningEntry {
        mnemonic: "unqualified_record",
        description: "Struct literal in a `let` binding without a type prefix.",
        id: 84,
    },
    WarningEntry {
        mnemonic: "unlabelled_break_in_labelled_loop",
        description: "Unlabelled `break` directly inside a labelled loop.",
        id: 85,
    },
    WarningEntry {
        mnemonic: "unlabelled_continue_in_labelled_loop",
        description: "Unlabelled `continue` directly inside a labelled loop.",
        id: 86,
    },
    WarningEntry {
        mnemonic: "guard_inexhaustive",
        description: "`guard` condition is not exhaustive and may panic.",
        id: 87,
    },
    WarningEntry {
        mnemonic: "guard_redundant_bang",
        description: "Redundant `!` on an exhaustive `guard`.",
        id: 88,
    },
    WarningEntry {
        mnemonic: "guard_redundant_else",
        description: "Redundant `else` on an exhaustive `guard`.",
        id: 89,
    },
    WarningEntry {
        mnemonic: "unused_lexcase",
        description: "`lexmatch`/`lexscan` branch that can never be selected because other branches takes precedence or its pattern matches nothing.",
        id: 90,
    },
    WarningEntry {
        mnemonic: "unused_errdefer",
        description: "unused `errdefer` statement",
        id: 91,
    },
    WarningEntry {
        mnemonic: "fragile_catch_all",
        description: "fragile `catch` handler that can be converted to `defer` or `errdefer`",
        id: 92,
    },
    WarningEntry {
        mnemonic: "unknown_constr_pat_on_exhaustive_type",
        description: "using `TypeName::..` pattern on a type not marked with `#non_exhaustive`",
        id: 93,
    },
    WarningEntry {
        mnemonic: "unknown_intrinsic",
        description: "`#intrinsic` attribute names an unknown intrinsic.",
        id: 94,
    },
    WarningEntry {
        mnemonic: "nan_pattern",
        description: "Pattern on a NaN constant, which never matches.",
        id: 95,
    },
    WarningEntry {
        mnemonic: "regex_runtime_fallback",
        description: "Regex match over the compile limits, which runs on the runtime engine.",
        id: 97,
    },
    WarningEntry {
        mnemonic: "cancellable_defer",
        description: "Fragile cancellable async code inside `defer`/`errdefer`",
        id: 98,
    },
    WarningEntry {
        mnemonic: "pending_deprecated",
        description: "Usage of an API marked `#pending_deprecated`, to migrate with `moon fix`.",
        id: 99,
    },
    WarningEntry {
        mnemonic: "mixed_multiline_string",
        description: "Mixed `$|` and `#|` prefixes in a multiline string.",
        id: 100,
    },
    WarningEntry {
        mnemonic: "unsafe_operation",
        description: "usage of an API marked `#unsafe`",
        id: 101,
    },
    WarningEntry {
        mnemonic: "pub_struct_all_private",
        description: "Public struct with only private fields.",
        id: 102,
    },
    WarningEntry {
        mnemonic: "based_int_float_literal",
        description: "Based integer literal overloaded as Float, Double, or Json.",
        id: 103,
    },
];

pub(super) fn get_warning_entry(id: u16) -> Option<&'static WarningEntry> {
    WARNING_ENTRIES.iter().find(|entry| entry.id == id)
}

pub(super) fn get_warning_entries_by_mnemonic(mnemonic: &str) -> Vec<&'static WarningEntry> {
    WARNING_ENTRIES
        .iter()
        .filter(|entry| entry.mnemonic.eq_ignore_ascii_case(mnemonic))
        .collect()
}

#[cfg(test)]
pub(super) fn warning_entries() -> &'static [WarningEntry] {
    WARNING_ENTRIES
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use anyhow::{Context, bail};
    use expect_test::expect_file;
    use moonutil::toolchain::BINARIES;

    use super::{WARNING_ENTRIES, get_warning_entries_by_mnemonic, get_warning_entry};

    fn warning_index_snapshot() -> String {
        WARNING_ENTRIES
            .iter()
            .map(|entry| format!("{:04}\t{}\t{}", entry.id, entry.mnemonic, entry.description))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn normalize_warn_help(output: &str) -> anyhow::Result<String> {
        let header = output
            .lines()
            .find(|line| line.starts_with("mnemonic"))
            .context("missing `moonc check -warn-help` table header")?;
        let description_start = header
            .find("description")
            .context("missing description column in `moonc check -warn-help`")?;
        header
            .find(" id ")
            .context("missing id column in `moonc check -warn-help`")?;
        header
            .find("state")
            .context("missing state column in `moonc check -warn-help`")?;

        let entries = output
            .lines()
            .skip_while(|line| !line.starts_with("mnemonic"))
            .skip(1)
            .filter_map(|line| {
                // Long mnemonics overflow their nominal column and shift the
                // remaining fields, so parse the id and state from the right.
                let (before_state, _) = line.trim_end().rsplit_once(' ')?;
                let (entry, id) = before_state.trim_end().rsplit_once(' ')?;
                let id = id.parse::<u16>().ok()?;
                let entry = entry.trim_end();
                let mnemonic_column = entry.get(..description_start)?;
                let (mnemonic, description) = if mnemonic_column.ends_with(char::is_whitespace) {
                    (mnemonic_column, entry.get(description_start..)?)
                } else {
                    let mnemonic_end = description_start
                        + entry.get(description_start..)?.find(char::is_whitespace)?;
                    (entry.get(..mnemonic_end)?, entry.get(mnemonic_end..)?)
                };
                Some(format!(
                    "{id:04}\t{}\t{}",
                    mnemonic.trim_end(),
                    description.trim()
                ))
            })
            .collect::<Vec<_>>();

        if entries.is_empty() {
            bail!("found no warning entries in `moonc check -warn-help` output");
        }

        Ok(entries.join("\n"))
    }

    #[test]
    fn preserves_duplicate_mnemonics() {
        let entries = get_warning_entries_by_mnemonic("unused_value");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, 1);
        assert_eq!(entries[1].id, 2);
    }

    #[test]
    fn keeps_long_mnemonics_split_correctly() {
        let entry = get_warning_entry(64).unwrap();
        assert_eq!(entry.mnemonic, "unannotated_toplevel_array");
        assert_eq!(entry.description, "Unannotated toplevel array");
    }

    #[test]
    fn warning_index_snapshot_matches_checked_in_entries() {
        expect_file!["snapshots/explain_warning_index.txt"].assert_eq(&warning_index_snapshot());
    }

    #[test]
    fn warning_index_snapshot_matches_moonc_warn_help() -> anyhow::Result<()> {
        let output = Command::new(&*BINARIES.moonc)
            .arg("check")
            .arg("-warn-help")
            .output()
            .with_context(|| format!("failed to run `{}`", BINARIES.moonc.display()))?;

        if !output.status.success() {
            bail!(
                "`moonc check -warn-help` failed:\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        expect_file!["snapshots/explain_warning_index.txt"]
            .assert_eq(&normalize_warn_help(std::str::from_utf8(&output.stdout)?)?);

        Ok(())
    }
}
