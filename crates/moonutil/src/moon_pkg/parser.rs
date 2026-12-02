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

use super::lexer::{decode_string, tokenize};
use super::syntax::{Dsl, FieldKey, SyntaxNode};
use super::{Rule, Span, parse_syntax};
use crate::target::TargetBackend;
use anyhow::Result;
use serde_json_lenient::{Map, Number, Value, json};

fn string(node: &SyntaxNode<'_>) -> Result<String> {
    decode_string(node.text, node.span.bytes.start).map_err(|bytes| {
        let mut pos = node.span.loc.start;
        let start = bytes.start - node.span.bytes.start;
        let end = bytes.end - node.span.bytes.start;
        pos.advance(&node.text[..start]);
        let from = pos;
        pos.advance(&node.text[start..end]);
        super::LexError {
            kind: super::LexErrorKind::StringEscape,
            bytes,
            loc: from..pos,
        }
        .into()
    })
}

fn value(node: &SyntaxNode<'_>) -> Result<Value> {
    Ok(match node.rule {
        Rule::true_kw => Value::Bool(true),
        Rule::false_kw => Value::Bool(false),
        Rule::string => Value::String(string(node)?),
        Rule::integer => {
            let n = node
                .text
                .parse::<i64>()
                .map(Number::from)
                .or_else(|_| node.text.parse::<u64>().map(Number::from))
                .map_err(|_| {
                    node.error(format_args!(
                        "integer literal `{}` is out of range",
                        node.text
                    ))
                })?;
            Value::Number(n)
        }
        Rule::array => Value::Array(node.children.iter().map(value).collect::<Result<_>>()?),
        Rule::object | Rule::arguments => Value::Object(object(node)?),
        _ => unreachable!("unexpected value rule {:?}", node.rule),
    })
}

fn object(node: &SyntaxNode<'_>) -> Result<Map<String, Value>> {
    let mut map = Map::new();
    let mut duplicate = None;
    for entry in node.children.iter().filter(|n| n.rule != Rule::comma) {
        let [key, expr] = entry.children.as_slice() else {
            unreachable!("a field has a key and value")
        };
        let name = if key.rule == Rule::string {
            string(key)?
        } else {
            key.text.to_owned()
        };
        if map.insert(name.clone(), value(expr)?).is_some() && duplicate.is_none() {
            duplicate = Some(key.error(format_args!("duplicate key `{name}`")));
        }
    }
    // All values in the object are read before its duplicate keys are rejected.
    duplicate.map_or(Ok(map), Err)
}

fn condition(node: &SyntaxNode<'_>) -> Result<Vec<TargetBackend>> {
    match node.rule {
        Rule::true_kw => return Ok(TargetBackend::all().to_vec()),
        Rule::false_kw => return Ok(Vec::new()),
        Rule::predicate => {}
        _ => unreachable!("unexpected condition rule {:?}", node.rule),
    }
    let name = &node.children[0];
    let arg = node.children.get(1);
    match (name.text, arg) {
        ("target", Some(target)) if target.rule == Rule::string => {
            let target_backend =
                TargetBackend::str_to_backend(&string(target)?).map_err(|err| target.error(err))?;
            Ok(TargetBackend::all()
                .iter()
                .copied()
                .filter(|backend| backend.matches_file_target(target_backend))
                .collect())
        }
        (op @ ("any" | "all" | "not"), Some(args)) if args.rule == Rule::conditions => {
            let sets: Vec<_> = args.children.iter().map(condition).collect::<Result<_>>()?;
            if op == "not" && sets.len() != 1 {
                return Err(name.error("`not` requires exactly one cfg expression"));
            }
            Ok(TargetBackend::all()
                .iter()
                .copied()
                .filter(|b| match op {
                    "all" => sets.iter().all(|s| s.contains(b)),
                    "any" => sets.iter().any(|s| s.contains(b)),
                    "not" => !sets[0].contains(b),
                    _ => unreachable!(),
                })
                .collect())
        }
        ("target", _) => Err(name.error("`target` requires `= \"...\"`")),
        ("all" | "any" | "not", _) => Err(name.error(format_args!(
            "`{}` requires parenthesized cfg conditions",
            name.text
        ))),
        _ => Err(name.error(format_args!(
            "unsupported `#cfg` condition `{}`; expected `target = \"...\"`, \
             `all(...)`, `any(...)`, `not(...)`, `true`, or `false`",
            name.text
        ))),
    }
}

fn import(node: &SyntaxNode<'_>, targets: Option<&[TargetBackend]>) -> Result<(String, Value)> {
    let (mut kind, mut items) = ("import", Vec::new());
    for part in &node.children {
        match part.rule {
            Rule::import_kw | Rule::for_kw => {}
            Rule::string => {
                kind = match string(part)?.as_str() {
                    "test" => "test-import",
                    "wbtest" => "wbtest-import",
                    _ => return Err(part.unexpected()),
                }
            }
            Rule::import_block => {
                for item in &part.children {
                    let (path, suffix) = item
                        .children
                        .split_first()
                        .expect("each import item has a path");
                    let path = string(path)?;
                    if suffix.is_empty() && targets.is_none() {
                        items.push(Value::String(path));
                        continue;
                    }
                    let mut object = Map::new();
                    object.insert("path".into(), Value::String(path));
                    for part in suffix {
                        match part.rule {
                            Rule::alias => {
                                object.insert("alias".into(), Value::String(part.text[1..].into()));
                            }
                            Rule::star => {
                                object.insert("import-all".into(), Value::Bool(true));
                            }
                            Rule::as_kw => {}
                            _ => unreachable!("unexpected import suffix {:?}", part.rule),
                        }
                    }
                    if let Some(targets) = targets {
                        object.insert("targets".into(), json!(targets));
                    }
                    items.push(Value::Object(object));
                }
            }
            _ => unreachable!("unexpected import rule {:?}", part.rule),
        }
    }
    Ok((kind.into(), Value::Array(items)))
}

impl Dsl {
    fn from_syntax(document: &SyntaxNode<'_>) -> Result<Self> {
        let mut dsl = Self::default();
        for statement in &document.children {
            let decl = &statement.children[0];
            let (key, name, value) = match decl.rule {
                Rule::assignment | Rule::call => {
                    let [key, expr] = decl.children.as_slice() else {
                        unreachable!("a declaration has a key and value")
                    };
                    let decoded = value(expr)?;
                    dsl.field_keys.push(FieldKey {
                        name: key.text.into(),
                        span: key.span.clone(),
                        removal: None,
                    });
                    if key.text == "options" && matches!(expr.rule, Rule::object | Rule::arguments)
                    {
                        dsl.retain_option_keys(document.text, statement, expr)?;
                    }
                    dsl.entries.push((key.text.into(), decoded));
                    continue;
                }
                Rule::import_decl => {
                    let (name, value) = import(decl, None)?;
                    (&decl.children[0], name, value)
                }
                Rule::conditional_import => {
                    let (block, attrs) = decl
                        .children
                        .split_last()
                        .expect("a conditional import ends with a block");
                    let mut targets = TargetBackend::all().to_vec();
                    for attr in attrs {
                        let args = &attr.children[1];
                        let [expr] = args.children.as_slice() else {
                            return Err(attr.error("`#cfg` requires exactly one cfg expression"));
                        };
                        let enabled = condition(expr)?;
                        targets.retain(|b| enabled.contains(b));
                    }
                    let (name, value) = import(block, Some(&targets))?;
                    (&block.children[0], name, value)
                }
                _ => unreachable!("unexpected declaration {:?}", decl.rule),
            };
            dsl.field_keys.push(FieldKey {
                name: name.clone(),
                span: key.span.clone(),
                removal: None,
            });
            dsl.entries.push((name, value));
        }
        Ok(dsl)
    }

    /// Removing an option includes its following comma and horizontal space.
    /// A lone option on one line can be replaced as a whole declaration.
    fn retain_option_keys(
        &mut self,
        source: &str,
        statement: &SyntaxNode<'_>,
        object: &SyntaxNode<'_>,
    ) -> Result<()> {
        let entries = &object.children;
        let single_line_entry =
            entries.len() <= 2 && statement.span.loc.start.line == statement.span.loc.end.line;
        for (i, entry) in entries
            .iter()
            .enumerate()
            .filter(|(_, n)| n.rule != Rule::comma)
        {
            let key = &entry.children[0];
            let name = if key.rule == Rule::string {
                string(key)?
            } else {
                key.text.to_owned()
            };
            let removal = if single_line_entry {
                statement.span.clone()
            } else if let Some(comma) = entries.get(i + 1).filter(|n| n.rule == Rule::comma) {
                let blanks = source[comma.span.bytes.end..]
                    .bytes()
                    .take_while(|b| matches!(b, b' ' | b'\t'))
                    .count();
                let mut end = comma.span.loc.end;
                end.column += blanks;
                Span {
                    bytes: key.span.bytes.start..comma.span.bytes.end + blanks,
                    loc: key.span.loc.start..end,
                }
            } else {
                entry.span.clone()
            };
            self.field_keys.push(FieldKey {
                name,
                span: key.span.clone(),
                removal: Some(removal),
            });
        }
        Ok(())
    }
}

/// Read a manifest for the existing field decoders. Consumers that need the
/// original spelling and positions throughout the tree can use `parse_syntax`.
pub fn parse(source: &str) -> Result<Dsl> {
    let tree = parse_syntax(source)?;
    Dsl::from_syntax(&tree).or_else(|error| {
        // A later bad escape takes precedence over a field or grammar error.
        tokenize(source)?;
        Err(error)
    })
}

#[test]
fn parse_conditional_import_blocks() {
    for (prefix, suffix, key) in [
        ("", "", "import"),
        ("", "for \"test\"", "test-import"),
        ("", "for \"wbtest\"", "wbtest-import"),
        ("\"test\"", "", "test-import"),
        ("\"wbtest\"", "", "wbtest-import"),
    ] {
        let dsl = parse(&format!(
            r#"
import {{ "example/common" }}
#cfg(target = "native")
import {prefix} {{
  "example/default",
  "example/renamed" @renamed,
  "example/legacy" as @legacy,
  "example/all" *,
}} {suffix}
import {{ "example/after" }}
"#,
        ))
        .unwrap();
        assert_eq!(
            dsl.entries,
            vec![
                ("import".to_owned(), json!(["example/common"])),
                (
                    key.to_owned(),
                    json!([
                        {"path": "example/default", "targets": ["Native", "LLVM"]},
                        {"path": "example/renamed", "alias": "renamed", "targets": ["Native", "LLVM"]},
                        {"path": "example/legacy", "alias": "legacy", "targets": ["Native", "LLVM"]},
                        {"path": "example/all", "import-all": true, "targets": ["Native", "LLVM"]},
                    ]),
                ),
                ("import".to_owned(), json!(["example/after"])),
            ],
        );
    }
}

#[test]
fn parse_import_cfg_expressions() {
    let all = &["Wasm", "WasmGC", "Js", "Native", "LLVM"][..];
    for (condition, targets) in [
        ("true", all),
        ("false", &[]),
        ("all()", all),
        ("any()", &[]),
        ("not(false)", all),
        ("not(true)", &[]),
        (r#"target = "wasm""#, &["Wasm"]),
        (r#"target = "wasm-gc""#, &["WasmGC"]),
        (r#"target = "js""#, &["Js"]),
        (r#"target = "native""#, &["Native", "LLVM"]),
        (r#"target = "llvm""#, &["LLVM"]),
        (r#"not(target = "native")"#, &["Wasm", "WasmGC", "Js"]),
        (
            r#"not(target = "llvm")"#,
            &["Wasm", "WasmGC", "Js", "Native"],
        ),
        (r#"all(target = "native", target = "llvm")"#, &["LLVM"]),
        (
            r#"all(target = "native", not(target = "llvm"))"#,
            &["Native"],
        ),
        (
            r#"any(target = "native", target = "llvm")"#,
            &["Native", "LLVM"],
        ),
        (
            r#"any(target = "native", target = "js",)"#,
            &["Js", "Native", "LLVM"],
        ),
        (
            r#"all(any(target = "native", target = "js"), not(target = "js"), true)"#,
            &["Native", "LLVM"],
        ),
        (r#"all(target = "native", target = "js")"#, &[]),
    ] {
        let source = format!("#cfg({condition},) import {{ \"example/dep\" }};");
        let dsl = parse(&source).unwrap();
        assert_eq!(
            dsl.entries,
            vec![(
                "import".to_owned(),
                json!([{"path": "example/dep", "targets": targets}]),
            )],
            "{source}",
        );
    }
}

#[test]
fn parse_stacked_import_cfg() {
    let dsl = parse(
        r#"
#cfg(any(target = "native", target = "js"))
// Both attributes apply to the following block.
#cfg(not(target = "js"))
import { "example/dep" }
"#,
    )
    .unwrap();
    assert_eq!(
        dsl.entries,
        vec![(
            "import".to_owned(),
            json!([{"path": "example/dep", "targets": ["Native", "LLVM"]}]),
        )],
    );
}

#[test]
fn report_misplaced_import_cfg() {
    for (source, line, column) in [
        (r#"#cfg(true) options("is-main": true)"#, 1, 1),
        ("#cfg(true)\nsupported_targets = \"native\"", 1, 1),
        ("#cfg(true)", 1, 1),
        ("#cfg(true)\n#cfg(false)\noptions()", 1, 1),
        ("import {\n  #cfg(true) \"a/b\"\n}", 2, 3),
        ("options(\n  \"is-main\": #cfg(true)\n)", 2, 14),
        ("#cfg(#cfg(true)) import {}", 1, 6),
    ] {
        assert_eq!(
            parse(source).unwrap_err().to_string(),
            format!(
                "Parsing error: `#cfg` can only be used before an import block at line {line}, column {column}"
            ),
            "{source}",
        );
    }
}

#[test]
fn report_unsupported_import_cfg_condition() {
    for (source, condition, line, column) in [
        (r#"#cfg(os = "linux") import {}"#, "os", 1, 6),
        (r#"#cfg(arch = "aarch64") import {}"#, "arch", 1, 6),
        ("#cfg(debug) import {}", "debug", 1, 6),
        ("#cfg(custom(true)) import {}", "custom", 1, 6),
        (
            "#cfg(all(target = \"native\",\n  os = \"linux\")) import {}",
            "os",
            2,
            3,
        ),
    ] {
        assert_eq!(
            parse(source).unwrap_err().to_string(),
            format!(
                "Parsing error: unsupported `#cfg` condition `{condition}`; expected `target = \"...\"`, `all(...)`, `any(...)`, `not(...)`, `true`, or `false` at line {line}, column {column}"
            ),
            "{source}",
        );
    }
}

#[test]
fn reject_invalid_import_cfg() {
    for source in [
        r#"#cfg(target = "unknown") import { "a/b" }"#,
        r#"#cfg(target = native) import { "a/b" }"#,
        r#"#cfg(target: "native") import { "a/b" }"#,
        r#"#cfg(os = "linux") import { "a/b" }"#,
        r#"#cfg(not()) import { "a/b" }"#,
        r#"#cfg(not(true, false)) import { "a/b" }"#,
        r#"#cfg() import { "a/b" }"#,
        r#"#cfg(true, false) import { "a/b" }"#,
        r#"#cfg(true) options("is-main": true)"#,
        r#"#cfg(true)"#,
        r#"import { #cfg(true) "a/b" }"#,
    ] {
        let error = parse(source).expect_err(source).to_string();
        assert!(error.contains("line 1, column"), "{source}: {error}");
    }
}

#[test]
fn parse_test() {
    let source = r#"
import {
  "path/to/pkg1",
  "path/to/pkg2" as @alias,
  "path/to/pkg3" @alias3,
}

import {
  "path/to/pkg1",
} for "test"

warnings = "-fragile_match+all@deprecated_syntax"

options(
  "is_main": true,
  "pre-build": [
    {
      "command": "wasmer run xx $input $output",
      "input": "input.mbt",
      "output": "output.moonpkg",
    }
  ],
  formatter: {
    "ignore": [
      "file1.mbt",
      "file2.mbt",
    ],
  },
  "supported-backends": {
    "file1.mbt": ["or", "js", ["and", "wasm", "release"]],
    "file2.mbt": ["native"],
    "file3.mbt": ["native"],
  },
)

f(
  label1: [],
  label2: {},
) 

    "#;

    let ast = parse(source).unwrap();
    expect_test::expect![[r#"
            [
                (
                    "import",
                    Array [
                        String("path/to/pkg1"),
                        Object {
                            "path": String("path/to/pkg2"),
                            "alias": String("alias"),
                        },
                        Object {
                            "path": String("path/to/pkg3"),
                            "alias": String("alias3"),
                        },
                    ],
                ),
                (
                    "test-import",
                    Array [
                        String("path/to/pkg1"),
                    ],
                ),
                (
                    "warnings",
                    String("-fragile_match+all@deprecated_syntax"),
                ),
                (
                    "options",
                    Object {
                        "is_main": Bool(true),
                        "pre-build": Array [
                            Object {
                                "command": String("wasmer run xx $input $output"),
                                "input": String("input.mbt"),
                                "output": String("output.moonpkg"),
                            },
                        ],
                        "formatter": Object {
                            "ignore": Array [
                                String("file1.mbt"),
                                String("file2.mbt"),
                            ],
                        },
                        "supported-backends": Object {
                            "file1.mbt": Array [
                                String("or"),
                                String("js"),
                                Array [
                                    String("and"),
                                    String("wasm"),
                                    String("release"),
                                ],
                            ],
                            "file2.mbt": Array [
                                String("native"),
                            ],
                            "file3.mbt": Array [
                                String("native"),
                            ],
                        },
                    },
                ),
                (
                    "f",
                    Object {
                        "label1": Array [],
                        "label2": Object {},
                    },
                ),
            ]
    "#]]
    .assert_debug_eq(&ast.entries);
}

#[test]
fn parse_import_alias_with_dash() {
    let source = r#"
import {
  "path/to/pkg" @pkg-A,
}
    "#;

    let ast = parse(source).unwrap();

    assert_eq!(ast.entries.len(), 1);
    assert_eq!(ast.entries[0].0, "import");
    assert_eq!(
        ast.entries[0].1,
        json!([
            {
                "path": "path/to/pkg",
                "alias": "pkg-A"
            }
        ])
    );
}

#[test]
fn parse_import_all_alias() {
    let source = r#"
import {
  "path/to/pkg" *,
}
    "#;

    let ast = parse(source).unwrap();

    assert_eq!(ast.entries.len(), 1);
    assert_eq!(ast.entries[0].0, "import");
    assert_eq!(
        ast.entries[0].1,
        json!([
            {
                "path": "path/to/pkg",
                "import-all": true
            }
        ])
    );
}

#[test]
fn parse_import_all_with_named_alias() {
    let source = r#"
import {
  "path/to/pkg" @pkg *,
}
    "#;

    let ast = parse(source).unwrap();

    assert_eq!(ast.entries.len(), 1);
    assert_eq!(ast.entries[0].0, "import");
    assert_eq!(
        ast.entries[0].1,
        json!([
            {
                "path": "path/to/pkg",
                "alias": "pkg",
                "import-all": true
            }
        ])
    );
}

#[test]
fn parse_legacy_import_syntax() {
    let source = r#"
import "test" {
  "path/to/pkg1",
}

import "wbtest" {
  "path/to/pkg2",
}
"#;
    let ast = parse(source).unwrap();
    expect_test::expect![[r#"
            [
                (
                    "test-import",
                    Array [
                        String("path/to/pkg1"),
                    ],
                ),
                (
                    "wbtest-import",
                    Array [
                        String("path/to/pkg2"),
                    ],
                ),
            ]
    "#]]
    .assert_debug_eq(&ast.entries);
}

#[test]
fn missing_array_separator_points_at_the_second_value() {
    let error = parse("a = [1 2]").unwrap_err();
    assert_eq!(
        error.to_string(),
        "Parsing error: unexpected token 2 at line 1, column 8"
    );
}

#[test]
fn parse_reports_integer_overflow() {
    let literal = format!("1{}", "0".repeat(400));
    let error = parse(&format!("options(value: {literal})")).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("Parsing error: integer literal `{literal}` is out of range at line 1, column 16")
    );
}

#[test]
fn declaration_keys_keep_their_token_spans_in_source_order() {
    let source = concat!(
        "// is-main in a comment\r\n",
        "options(\"猫\": {\"is-main\": true}, \"is-main\": true)\n",
        "options = {\"is_main\": false}\n",
        "pkgtype(kind: \"library\")\n",
        "#cfg(true) import {} for \"test\"",
    );
    let dsl = parse(source).unwrap();
    let keys: Vec<_> = dsl
        .field_keys()
        .map(|(name, span)| {
            let start = span.loc.start;
            let end = span.loc.end;
            (
                name,
                &source[span.bytes.clone()],
                (start.line, start.column),
                (end.line, end.column),
            )
        })
        .collect();
    assert_eq!(
        keys,
        [
            ("options", "options", (2, 1), (2, 8)),
            ("猫", "\"猫\"", (2, 9), (2, 12)),
            ("is-main", "\"is-main\"", (2, 33), (2, 42)),
            ("options", "options", (3, 1), (3, 8)),
            ("is_main", "\"is_main\"", (3, 12), (3, 21)),
            ("pkgtype", "pkgtype", (4, 1), (4, 8)),
            ("test-import", "import", (5, 12), (5, 18)),
        ]
    );
}

#[test]
fn unexpected_string_shows_its_source_spelling() {
    let error = parse(r#"import {} for "x\u0041""#).unwrap_err();
    assert_eq!(
        error.to_string(),
        r#"Parsing error: unexpected token "x\u0041" at line 1, column 15"#
    );
}

#[test]
fn duplicate_keys_report_the_repeated_key_after_unicode() {
    for source in [
        "options(\r\n  \"猫\": \"😀\", \"猫\": true)",
        "options = {\r\n  \"猫\": \"😀\", \"猫\": true}",
    ] {
        assert_eq!(
            parse(source).unwrap_err().to_string(),
            "Parsing error: duplicate key `猫` at line 2, column 13",
        );
    }
}
