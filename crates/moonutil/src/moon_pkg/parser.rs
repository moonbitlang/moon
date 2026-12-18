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

use anyhow::Context;
use chumsky::{error::RichReason, input::MappedInput, prelude::*};

use super::{
    cfg,
    lexer::{self, Token, TokenKind},
    lower::ParseError,
    syntax::*,
};
use crate::source::Span;
use TokenKind as T;
#[cfg(test)]
use serde_json_lenient::json;

type Tokens<'a> = MappedInput<'a, TokenKind, Span, &'a [Token]>;
type Error<'a> = extra::Err<Rich<'a, TokenKind, Span>>;
trait Rule<'a, T>: Parser<'a, Tokens<'a>, T, Error<'a>> + Clone {}
impl<'a, T, P: Parser<'a, Tokens<'a>, T, Error<'a>> + Clone> Rule<'a, T> for P {}

fn string<'a>() -> impl Rule<'a, String> {
    select! { T::String(value) => value }
}

fn ident<'a>() -> impl Rule<'a, String> {
    select! { T::Ident(name) => name }
}

fn list<'a, O: 'a>(left: T, item: impl Rule<'a, O>, right: T) -> impl Rule<'a, Vec<O>> {
    item.separated_by(just(T::Comma))
        .allow_trailing()
        .collect()
        .delimited_by(just(left), just(right))
}

fn field<'a>(
    key: impl Rule<'a, String>,
    value: impl Rule<'a, Located<Expr>>,
) -> impl Rule<'a, Field> {
    key.spanned()
        .then_ignore(just(T::Colon))
        .then(value)
        // The list consumes the comma. Remember its span for field removal.
        .then(just(T::Comma).to_span().rewind().or_not())
        .map(|((key, value), comma)| Field { key, value, comma })
}

fn expression<'a>() -> impl Rule<'a, Located<Expr>> {
    recursive(|expr| {
        choice((
            select! { T::String(s) => Expr::String(s), T::Int(n) => Expr::Integer(n),
            T::True => Expr::Bool(true), T::False => Expr::Bool(false) },
            list(T::LBracket, expr.clone(), T::RBracket).map(Expr::Array),
            list(T::LBrace, field(ident().or(string()), expr), T::RBrace).map(Expr::Object),
        ))
        .spanned()
    })
}

fn cfg_attribute<'a>() -> impl Rule<'a, Located<CfgAttribute>> {
    let condition = recursive(|condition| {
        let target = just(T::Ident("target".into()))
            .then_ignore(just(T::Equal))
            .ignore_then(string().spanned())
            .map(CfgExpr::Target);
        let op = ident()
            .try_map(|name, span| name.parse::<CfgOp>().map_err(|err| Rich::custom(span, err)))
            .spanned();
        let call = op
            .then(list(T::LParen, condition, T::RParen))
            .map(|(op, args)| CfgExpr::Call { op, args });
        choice((
            target,
            call,
            select! { T::True => CfgExpr::Bool(true), T::False => CfgExpr::Bool(false) },
        ))
        .spanned()
    });
    just(T::Cfg)
        .to_span()
        .then(list(T::LParen, condition, T::RParen))
        .try_map(|(keyword, conditions), _| {
            let [condition] = conditions
                .try_into()
                .map_err(|_| Rich::custom(keyword, "`#cfg` requires exactly one cfg expression"))?;
            Ok(CfgAttribute { condition })
        })
        .spanned()
}

struct ImportBody {
    items: Vec<Located<ImportItem>>,
    kind: Option<Located<String>>,
}

fn import_body<'a>() -> impl Rule<'a, ImportBody> {
    let optional = select! { T::Ident(name) if name == "optional" => name }
        .to_span()
        .or_not();
    let alias = just(T::As)
        .or_not()
        .ignore_then(select! { T::PackageName(alias) => alias }.spanned());
    let item = optional
        .then(string().spanned())
        .then(alias.or_not())
        .then(just(T::Star).to_span().or_not())
        .map(|(((optional, path), alias), star)| ImportItem {
            optional,
            path,
            alias,
            star,
        })
        .spanned();
    let items = list(T::LBrace, item, T::RBrace);
    let kind = select! { T::String(s) if matches!(s.as_str(), "test" | "wbtest") => s }.spanned();
    let legacy = kind
        .then(items.clone())
        .map(|(kind, items)| (items, Some(kind)));
    let modern = items.then(just(T::For).ignore_then(kind).or_not());
    legacy
        .or(modern)
        .map(|(items, kind)| ImportBody { items, kind })
}

fn named_declaration<'a>() -> impl Rule<'a, Declaration> {
    let expr = expression();
    let assignment = ident()
        .spanned()
        .then_ignore(just(T::Equal))
        .then(expr.clone())
        .map(|(key, value)| Declaration::Assign { key, value });
    let call = ident()
        .spanned()
        .then(list(
            T::LParen,
            field(ident().or(string()), expr),
            T::RParen,
        ))
        .map(|(key, args)| Declaration::Call { key, args });
    assignment.or(call)
}

fn declarations<'a>() -> impl Rule<'a, Vec<Located<Declaration>>> {
    let named = named_declaration();
    let attribute = cfg_attribute();
    let body = import_body();
    custom(move |input| {
        let mut declarations = Vec::new();
        while let Some(head) = input.peek_ref() {
            let start = input.cursor();
            let declaration = match head {
                T::Cfg | T::Import => {
                    let mut conditions = Vec::new();
                    while input.peek_ref() == Some(&T::Cfg) {
                        conditions.push(input.parse(&attribute)?);
                    }
                    let keyword =
                        just(T::Import)
                            .to_span()
                            .map_err(|error| match conditions.first() {
                                Some(first) => Rich::custom(first.span.clone(), cfg::IMPORT_ONLY),
                                None => error,
                            });
                    let keyword = input.parse(keyword)?;
                    let ImportBody { items, kind } = input.parse(&body)?;
                    Declaration::Import {
                        conditions,
                        keyword,
                        items,
                        kind,
                    }
                }
                _ => input.parse(&named)?,
            };
            if input.peek_ref() == Some(&T::Semi) {
                input.skip();
            }
            declarations.push(Located::new(declaration, input.span_since(&start)));
        }
        Ok(declarations)
    })
}

/// Parse manifest syntax, retaining the original source range of each node.
pub fn parse_syntax(source: &str) -> anyhow::Result<Vec<Located<Declaration>>> {
    parse_syntax_region(source, 0..source.len())
}

// Readers without structured diagnostics format the error while the full
// original input is still available.
fn parse_error(source: &str, error: ParseError) -> anyhow::Error {
    let start = error.span().loc(source).start;
    anyhow::anyhow!(
        "Parsing error: {error} at line {}, column {}",
        start.line,
        start.column
    )
}

fn parse_syntax_region(
    source: &str,
    region: std::ops::Range<usize>,
) -> anyhow::Result<Vec<Located<Declaration>>> {
    let input = source.get(region.clone()).with_context(|| {
        format!(
            "invalid source region {region:?} for {} UTF-8 bytes",
            source.len()
        )
    })?;
    let tokens = lexer::tokenize(input, region.start).map_err(|error| {
        let start = error.span.loc(source).start;
        anyhow::anyhow!("{error} at line {}, column {}", start.line, start.column)
    })?;
    parse_tokens(source, tokens).map_err(|error| parse_error(source, error))
}

pub(crate) fn parse_tokens(
    source: &str,
    mut tokens: Vec<Token>,
) -> Result<Vec<Located<Declaration>>, ParseError> {
    let eof = tokens.pop().expect("tokenize always emits EOF").span;
    let input: Tokens<'_> = tokens.as_slice().map(eof, |t: &Token| (&t.kind, &t.span));
    declarations().parse(input).into_result().map_err(|errors| {
        let err = errors.first().expect("failed parse has a diagnostic");
        let span = err.span().clone();
        match err.reason() {
            RichReason::Custom(message) => ParseError::InvalidCfg {
                message: message.clone(),
                span,
            },
            _ if err.found() == Some(&T::Cfg) => ParseError::InvalidCfg {
                message: cfg::IMPORT_ONLY.into(),
                span,
            },
            _ => ParseError::UnexpectedToken {
                spelling: if span.bytes.is_empty() {
                    "<EOF>"
                } else {
                    &source[span.bytes.clone()]
                }
                .to_owned(),
                span,
            },
        }
    })
}

/// Decode located declarations into the ordered entries used by manifest readers.
pub fn parse(source: &str) -> anyhow::Result<Dsl> {
    parse_region(source, 0..source.len())
}

/// Parse declarations within a source region, retaining coordinates in the
/// original text for tokens, errors, and decoded fields.
pub(crate) fn parse_region(source: &str, region: std::ops::Range<usize>) -> anyhow::Result<Dsl> {
    let declarations = parse_syntax_region(source, region.clone())?;
    // Lowering may inspect whitespace after a token. Keep absolute offsets
    // valid while preventing that lookahead from leaving the parsed region.
    super::lower_declarations(&source[..region.end], declarations)
        .map_err(|error| parse_error(source, error))
}

#[test]
fn region_errors_use_original_coordinates() {
    for (input, message) in [
        (
            "import { \"a/b\" )",
            "unexpected token ) at line 2, column 16",
        ),
        ("import {", "unexpected token <EOF> at line 2, column 9"),
        ("  ?", "unrecognized token at line 2, column 3"),
        (
            "  \"😀\\",
            "unterminated string literal at line 2, column 6",
        ),
        (
            r#"  "é\q""#,
            "cannot decode string escape at line 2, column 5",
        ),
        (
            r#"import { "a/\q" }"#,
            "cannot decode string escape at line 2, column 13",
        ),
        (
            "value = 999999999999999999999999999999999",
            "is out of range at line 2, column 9",
        ),
    ] {
        let prefix = "#!猫\r\n";
        let source = format!("{prefix}{input}\nfn main {{}}");
        let error = parse_region(&source, prefix.len()..prefix.len() + input.len()).unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
    }
}

#[test]
fn region_bounds_are_checked_before_slicing() {
    let source = "猫";
    for region in [1..source.len(), source.len()..0, 0..source.len() + 1] {
        let error = parse_region(source, region).unwrap_err();
        assert!(
            error.to_string().contains("invalid source region"),
            "{error}"
        );
    }
    assert!(
        parse_region(source, source.len()..source.len())
            .unwrap()
            .iter()
            .next()
            .is_none()
    );
}

#[test]
fn syntax_keeps_nested_value_spans_in_the_original_text() {
    let source = "options(\r\n  \"猫\": [\"\\u0041\", { \"x\": 23 }], // next\r\n  flag: true);";
    let [declaration] = parse_syntax(source).unwrap().try_into().unwrap();
    assert_eq!(&source[declaration.span.bytes], source);
    let Declaration::Call { args, .. } = declaration.inner else {
        panic!("expected options call")
    };
    let [first, _flag] = args.as_slice() else {
        panic!("expected two fields")
    };
    assert_eq!(&source[first.key.span.bytes.clone()], "\"猫\"");
    assert_eq!(&source[first.comma.as_ref().unwrap().bytes.clone()], ",");
    let Expr::Array(items) = &first.value.inner else {
        panic!("expected array")
    };
    let [escaped, object] = items.as_slice() else {
        panic!("expected two elements")
    };
    assert!(matches!(&escaped.inner, Expr::String(s) if s == "A"));
    assert_eq!(&source[escaped.span.bytes.clone()], "\"\\u0041\"");
    let loc = escaped.span.loc(source);
    assert_eq!(
        (loc.start.line, loc.start.column, loc.end.column),
        (2, 9, 17)
    );
    let Expr::Object(fields) = &object.inner else {
        panic!("expected object")
    };
    assert_eq!(&source[fields[0].value.span.bytes.clone()], "23");
}

#[test]
fn syntax_keeps_cfg_and_import_item_locations_before_target_selection() {
    let source = "#cfg(not(target = \"native\"))\r\nimport { \"猫\" as @cat * } for \"test\";";
    let [declaration] = parse_syntax(source).unwrap().try_into().unwrap();
    let Declaration::Import {
        conditions,
        keyword,
        items,
        kind,
    } = declaration.inner
    else {
        panic!("expected import")
    };
    let spelling = |span: &Span| &source[span.bytes.clone()];
    let attribute = &conditions[0];
    assert_eq!(spelling(&attribute.span), "#cfg(not(target = \"native\"))");
    let CfgExpr::Call { op, args } = &attribute.condition.inner else {
        panic!("expected not")
    };
    assert_eq!(spelling(&op.span), "not");
    assert_eq!(spelling(&args[0].span), "target = \"native\"");
    assert_eq!(spelling(&keyword), "import");
    let item = &items[0];
    assert_eq!(spelling(&item.span), "\"猫\" as @cat *");
    assert_eq!(spelling(&item.path.span), "\"猫\"");
    assert_eq!(spelling(&item.alias.as_ref().unwrap().span), "@cat");
    assert_eq!(spelling(item.star.as_ref().unwrap()), "*");
    assert_eq!(spelling(&kind.unwrap().span), "\"test\"");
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
        ("name = \"猫\";\n  #cfg(true)\n// no import\n", 2, 3),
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
        ("#cfg(true)\n#cfg(os = \"linux\") import {}", "os", 2, 6),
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
            let loc = span.loc(source);
            (
                name,
                &source[span.bytes.clone()],
                (loc.start.line, loc.start.column),
                (loc.end.line, loc.end.column),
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
    for (prefix, line) in [("", 1), ("#cfg(true)\n", 2)] {
        let source = format!(r#"{prefix}import {{}} for "x\u0041""#);
        assert_eq!(
            parse(&source).unwrap_err().to_string(),
            format!(r#"Parsing error: unexpected token "x\u0041" at line {line}, column 15"#)
        );
    }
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

#[cfg(test)]
mod diagnostic_snapshots {
    use super::parse;
    use expect_test::expect;

    #[test]
    fn bare_declaration_name() {
        let error = parse("name").unwrap_err();
        expect!["Parsing error: unexpected token <EOF> at line 1, column 5"]
            .assert_eq(&error.to_string());
    }

    #[test]
    fn missing_colon_after_a_quoted_key() {
        let error = parse(r#"options("猫" true)"#).unwrap_err();
        expect!["Parsing error: unexpected token true at line 1, column 13"]
            .assert_eq(&error.to_string());
    }

    #[test]
    fn unclosed_array_after_a_trailing_comment() {
        let error = parse("targets = [\"js\", // more targets\r\n").unwrap_err();
        expect!["Parsing error: unexpected token <EOF> at line 2, column 1"]
            .assert_eq(&error.to_string());
    }

    #[test]
    fn missing_import_alias_after_as() {
        let error = parse("#cfg(true)\nimport { \"dep\" as }").unwrap_err();
        expect!["Parsing error: unexpected token } at line 2, column 19"]
            .assert_eq(&error.to_string());
    }

    #[test]
    fn duplicate_option_followed_by_an_incomplete_assignment() {
        let error = parse("options(link: true, link: false)\nwarnings =").unwrap_err();
        expect!["Parsing error: unexpected token <EOF> at line 2, column 11"]
            .assert_eq(&error.to_string());
    }
}
