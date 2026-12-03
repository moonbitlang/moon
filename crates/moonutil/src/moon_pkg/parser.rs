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

use crate::moon_pkg::{
    lexer,
    syntax::{Dsl, FieldKey},
};
use crate::target::TargetBackend;

use super::lexer::{Span, Token, TokenKind};
use anyhow::anyhow;
use serde_json_lenient::{Map, Number, Value, json};
use std::{cell::Cell, fmt};

struct ObjectEntry {
    key: String,
    value: Value,
    key_span: Span,
    removal: Span,
}

/// Parser for MoonPkg DSL
pub struct Parser<'src> {
    source: &'src str,
    /// The whole token stream, including EOF
    tokens: Vec<Token>,
    /// Index of the next unconsumed token
    index: Cell<usize>,
}

#[derive(Debug)]
pub enum ParseError {
    UnexpectedToken { spelling: String, loc: lexer::Loc },
    IntegerOutOfRange { literal: String, loc: lexer::Loc },
    DuplicateKey { key: String, loc: lexer::Loc },
    InvalidCfg { message: String, loc: lexer::Loc },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::DuplicateKey { key, loc } => write!(
                f,
                "duplicate key `{key}` at line {}, column {}",
                loc.start.line, loc.start.column
            ),
            ParseError::InvalidCfg { message, loc } => write!(
                f,
                "{message} at line {}, column {}",
                loc.start.line, loc.start.column
            ),
            ParseError::UnexpectedToken { spelling, loc } => {
                if spelling == "#cfg" {
                    write!(f, "`#cfg` can only be used before an import block")?;
                } else {
                    write!(f, "unexpected token {spelling}")?;
                }
                write!(
                    f,
                    " at line {}, column {}",
                    loc.start.line, loc.start.column
                )
            }
            ParseError::IntegerOutOfRange { literal, loc } => {
                write!(
                    f,
                    "integer literal `{literal}` is out of range at line {}, column {}",
                    loc.start.line, loc.start.column
                )
            }
        }
    }
}

impl Parser<'_> {
    fn spelling(&self, token: &Token) -> &str {
        match token.kind {
            TokenKind::Eof => "<EOF>",
            _ => &self.source[token.span.bytes.clone()],
        }
    }

    fn unexpected(&self, token: &Token) -> ParseError {
        ParseError::UnexpectedToken {
            spelling: self.spelling(token).to_owned(),
            loc: token.span.loc.clone(),
        }
    }

    /// Peek next unconsumed token
    pub fn peek(&self) -> &Token {
        self.peek_nth(0)
    }

    /// Peek the n-th unconsumed token
    ///
    /// If n == 0, same as `peek()`
    /// If n == 1, peek the token next to `peek()`
    /// If out of bounds, return the last token `EOF`
    fn peek_nth(&self, n: usize) -> &Token {
        if self.index.get() + n >= self.tokens.len() {
            return &self.tokens[self.index.get() - 1];
        }
        &self.tokens[self.index.get() + n]
    }

    /// Consume the next unconsumed token
    pub fn skip(&self) {
        self.index.set(self.index.get() + 1)
    }

    fn parse_string(&self) -> Result<String, ParseError> {
        match &self.peek().kind {
            TokenKind::String(s) => {
                self.skip();
                Ok(s.clone())
            }
            _ => Err(self.unexpected(self.peek())),
        }
    }

    /// Parse a series of elements surrounded by `l` and `r`, separated by `sep`,
    /// the parsing function `f` is used to parse each element.
    ///
    /// Note: allows trailing separator.
    fn surround_series<T, F>(
        &self,
        l: TokenKind,
        r: TokenKind,
        sep: TokenKind,
        f: F,
    ) -> Result<Vec<T>, ParseError>
    where
        F: Fn(&Self) -> Result<T, ParseError>,
    {
        if self.peek().kind != l {
            return Err(self.unexpected(self.peek()));
        }
        self.skip(); // skip l
        let mut elems = Vec::new();
        if self.peek().kind != r {
            loop {
                let expr = f(self)?;
                elems.push(expr);
                let next = &self.peek().kind;
                if next == &r {
                    break;
                } else if next == &sep {
                    self.skip();
                    // handle trailing comma
                    if self.peek().kind == r {
                        break;
                    }
                } else {
                    return Err(self.unexpected(self.peek()));
                }
            }
        }
        self.skip(); // skip r
        Ok(elems)
    }

    fn parse_array(&self) -> Result<Value, ParseError> {
        match &self.peek().kind {
            TokenKind::LBracket => {
                let elems = self.surround_series(
                    TokenKind::LBracket,
                    TokenKind::RBracket,
                    TokenKind::Comma,
                    |s| s.parse_expr(),
                );
                Ok(json!(elems?))
            }
            _ => Err(self.unexpected(self.peek())),
        }
    }

    fn parse_map_elem(&self) -> Result<(String, Value), ParseError> {
        let key = self.parse_string()?;
        let TokenKind::Colon = &self.peek().kind else {
            return Err(self.unexpected(self.peek()));
        };
        self.skip();
        let value = self.parse_expr()?;
        Ok((key, value))
    }

    fn parse_map_entries(&self) -> Result<Vec<ObjectEntry>, ParseError> {
        self.surround_series(
            TokenKind::LBrace,
            TokenKind::RBrace,
            TokenKind::Comma,
            |s| {
                let span = s.peek().span.clone();
                let (key, value) = s.parse_map_elem()?;
                Ok(s.object_entry(key, value, span))
            },
        )
    }

    fn object_entry(&self, key: String, value: Value, key_span: Span) -> ObjectEntry {
        // A trailing comma is optional, so removing the last entry can leave the
        // previous comma in place. Include horizontal space after a removed comma.
        let last = &self.tokens[self.index.get() - 1];
        let mut end = last.span.loc.end;
        let mut byte_end = last.span.bytes.end;
        if self.peek().kind == TokenKind::Comma {
            let comma = &self.peek().span;
            let blanks = self.source[comma.bytes.end..]
                .bytes()
                .take_while(|b| matches!(b, b' ' | b'\t'))
                .count();
            byte_end = comma.bytes.end + blanks;
            end = comma.loc.end;
            end.column += blanks;
        }
        let removal = Span {
            bytes: key_span.bytes.start..byte_end,
            loc: key_span.loc.start..end,
        };
        ObjectEntry {
            key,
            value,
            key_span,
            removal,
        }
    }

    fn unique_object(
        entries: Vec<ObjectEntry>,
        mut options: Option<&mut Dsl>,
    ) -> Result<Value, ParseError> {
        let mut object = Map::new();
        for ObjectEntry {
            key,
            value,
            key_span: span,
            removal,
        } in entries
        {
            if object.insert(key.clone(), value).is_some() {
                return Err(ParseError::DuplicateKey { key, loc: span.loc });
            }
            if let Some(dsl) = options.as_deref_mut() {
                dsl.field_keys.push(FieldKey {
                    name: key,
                    span,
                    removal: Some(removal),
                });
            }
        }
        Ok(Value::Object(object))
    }

    fn parse_integer(&self) -> Result<Value, ParseError> {
        let TokenKind::Int(literal) = &self.peek().kind else {
            return Err(self.unexpected(self.peek()));
        };
        // Preserve the integer range for field-level type checking during conversion.
        let number = literal
            .parse::<i64>()
            .map(Number::from)
            .or_else(|_| literal.parse::<u64>().map(Number::from))
            .map_err(|_| ParseError::IntegerOutOfRange {
                literal: literal.clone(),
                loc: self.peek().span.loc.clone(),
            })?;
        self.skip();
        Ok(Value::Number(number))
    }

    fn parse_expr(&self) -> Result<Value, ParseError> {
        match &self.peek().kind {
            TokenKind::LBracket => self.parse_array(),
            TokenKind::LBrace => Self::unique_object(self.parse_map_entries()?, None),
            TokenKind::True => {
                self.skip();
                Ok(json!(true))
            }
            TokenKind::False => {
                self.skip();
                Ok(json!(false))
            }
            TokenKind::String(s) => {
                self.skip();
                Ok(json!(s))
            }
            TokenKind::Int(_) => self.parse_integer(),
            _ => Err(self.unexpected(self.peek())),
        }
    }

    fn parse_arguments(&self) -> Result<Vec<ObjectEntry>, ParseError> {
        self.surround_series(
            TokenKind::LParen,
            TokenKind::RParen,
            TokenKind::Comma,
            |s| {
                let token = s.peek();
                match (&token.kind, &s.peek_nth(1).kind) {
                    (TokenKind::Ident(key) | TokenKind::String(key), TokenKind::Colon) => {
                        s.skip(); // label
                        s.skip(); // colon
                        Ok(s.object_entry(key.clone(), s.parse_expr()?, token.span.clone()))
                    }
                    _ => Err(s.unexpected(token)),
                }
            },
        )
    }

    /// Evaluate a target-only cfg expression to its exact set of backends.
    fn parse_cfg_expr(&self) -> Result<Vec<TargetBackend>, ParseError> {
        let token = self.peek();
        match &token.kind {
            TokenKind::True => {
                self.skip();
                Ok(TargetBackend::all().to_vec())
            }
            TokenKind::False => {
                self.skip();
                Ok(Vec::new())
            }
            TokenKind::Ident(name) if name == "target" => {
                self.skip();
                if self.peek().kind != TokenKind::Equal {
                    return Err(self.unexpected(self.peek()));
                }
                self.skip();
                let token = self.peek();
                let name = self.parse_string()?;
                let target =
                    TargetBackend::str_to_backend(&name).map_err(|err| ParseError::InvalidCfg {
                        message: err.to_string(),
                        loc: token.span.loc.clone(),
                    })?;
                // Expand native to include LLVM before evaluating boolean conditions,
                // matching source-file selection and the compiler's #cfg semantics.
                Ok(TargetBackend::all()
                    .iter()
                    .copied()
                    .filter(|backend| backend.matches_file_target(target))
                    .collect())
            }
            TokenKind::Ident(op) if matches!(op.as_str(), "all" | "any" | "not") => {
                self.skip();
                let args = self.surround_series(
                    TokenKind::LParen,
                    TokenKind::RParen,
                    TokenKind::Comma,
                    Self::parse_cfg_expr,
                )?;
                if op == "not" && args.len() != 1 {
                    return Err(ParseError::InvalidCfg {
                        message: "`not` requires exactly one cfg expression".to_owned(),
                        loc: token.span.loc.clone(),
                    });
                }
                Ok(TargetBackend::all()
                    .iter()
                    .copied()
                    .filter(|backend| match op.as_str() {
                        "all" => args.iter().all(|targets| targets.contains(backend)),
                        "any" => args.iter().any(|targets| targets.contains(backend)),
                        "not" => !args[0].contains(backend),
                        _ => unreachable!(),
                    })
                    .collect())
            }
            TokenKind::Cfg => Err(self.unexpected(token)),
            _ => Err(ParseError::InvalidCfg {
                message: format!(
                    "unsupported `#cfg` condition `{}`; expected `target = \"...\"`, \
                     `all(...)`, `any(...)`, `not(...)`, `true`, or `false`",
                    self.spelling(token)
                ),
                loc: token.span.loc.clone(),
            }),
        }
    }

    fn parse_import_conditions(&self) -> Result<Vec<TargetBackend>, ParseError> {
        let cfg_token = self.peek();
        let mut targets = TargetBackend::all().to_vec();
        while self.peek().kind == TokenKind::Cfg {
            let token = self.peek();
            self.skip();
            let args = self.surround_series(
                TokenKind::LParen,
                TokenKind::RParen,
                TokenKind::Comma,
                Self::parse_cfg_expr,
            )?;
            let [condition] = args.as_slice() else {
                return Err(ParseError::InvalidCfg {
                    message: "`#cfg` requires exactly one cfg expression".to_owned(),
                    loc: token.span.loc.clone(),
                });
            };
            targets.retain(|backend| condition.contains(backend));
        }
        if self.peek().kind != TokenKind::Import {
            return Err(self.unexpected(cfg_token));
        }
        Ok(targets)
    }

    fn parse_import_statement(
        &self,
        targets: Option<&[TargetBackend]>,
    ) -> Result<(String, Value), ParseError> {
        self.skip(); // skip 'import'
        let legacy_kind = match &self.peek().kind {
            // Legacy syntax: import "test" { ... } / import "wbtest" { ... }.
            TokenKind::String(s) if s == "test" => {
                self.skip();
                Some("test-import")
            }
            TokenKind::String(s) if s == "wbtest" => {
                self.skip();
                Some("wbtest-import")
            }
            TokenKind::String(_) => {
                return Err(self.unexpected(self.peek()));
            }
            _ => None,
        };
        let import_items = self.surround_series(
            TokenKind::LBrace,
            TokenKind::RBrace,
            TokenKind::Comma,
            |s| {
                let path = s.parse_string()?;
                match &s.peek().kind {
                    TokenKind::As => {
                        // deprecated syntax: "path/to/pkg" as @alias
                        s.skip();
                        let TokenKind::PackageName(alias) = &s.peek().kind else {
                            return Err(s.unexpected(s.peek()));
                        };
                        let alias = alias.clone();
                        s.skip();
                        Ok(s.parse_import_object(path.clone(), Some(alias), targets))
                    }
                    TokenKind::PackageName(alias) => {
                        let alias = alias.clone();
                        s.skip();
                        Ok(s.parse_import_object(path.clone(), Some(alias), targets))
                    }
                    TokenKind::Star => {
                        s.skip();
                        Ok(s.import_object(path.clone(), None, true, targets))
                    }
                    _ => Ok(s.import_object(path.clone(), None, false, targets)),
                }
            },
        )?;
        let import_kind = if let Some(kind) = legacy_kind {
            kind
        } else if let TokenKind::For = &self.peek().kind {
            self.skip();
            let kind = match &self.peek().kind {
                TokenKind::String(s) if s == "test" => "test-import",
                TokenKind::String(s) if s == "wbtest" => "wbtest-import",
                _ => {
                    return Err(self.unexpected(self.peek()));
                }
            };
            self.skip();
            kind
        } else {
            "import"
        };
        Ok((String::from(import_kind), Value::Array(import_items)))
    }

    fn parse_import_object(
        &self,
        path: String,
        alias: Option<String>,
        targets: Option<&[TargetBackend]>,
    ) -> Value {
        let import_all = if matches!(self.peek().kind, TokenKind::Star) {
            self.skip();
            true
        } else {
            false
        };
        self.import_object(path, alias, import_all, targets)
    }

    fn import_object(
        &self,
        path: String,
        alias: Option<String>,
        import_all: bool,
        targets: Option<&[TargetBackend]>,
    ) -> Value {
        if alias.is_none() && !import_all && targets.is_none() {
            return json!(path);
        }
        let mut object = Map::new();
        object.insert("path".to_string(), json!(path));
        if let Some(alias) = alias {
            object.insert("alias".to_string(), json!(alias));
        }
        if import_all {
            object.insert("import-all".to_string(), json!(true));
        }
        if let Some(targets) = targets {
            object.insert("targets".to_string(), json!(targets));
        }
        Value::Object(object)
    }

    fn parse_statement(&self, dsl: &mut Dsl) -> Result<(String, Value), ParseError> {
        let name = self.peek();
        match &name.kind {
            TokenKind::Import | TokenKind::Cfg => {
                let targets = if name.kind == TokenKind::Cfg {
                    Some(self.parse_import_conditions()?)
                } else {
                    None
                };
                let span = self.peek().span.clone();
                let (kind, items) = self.parse_import_statement(targets.as_deref())?;
                dsl.field_keys.push(FieldKey {
                    name: kind.clone(),
                    span,
                    removal: None,
                });
                Ok((kind, items))
            }
            TokenKind::Ident(key) => {
                self.skip();
                dsl.field_keys.push(FieldKey {
                    name: key.clone(),
                    span: name.span.clone(),
                    removal: None,
                });
                let mut entries = match self.peek().kind {
                    TokenKind::LParen => self.parse_arguments()?,
                    TokenKind::Equal => {
                        self.skip();
                        if self.peek().kind != TokenKind::LBrace {
                            return Ok((key.clone(), self.parse_expr()?));
                        }
                        self.parse_map_entries()?
                    }
                    _ => return Err(self.unexpected(name)),
                };
                if key == "options"
                    && let [entry] = entries.as_mut_slice()
                {
                    let close = &self.tokens[self.index.get() - 1].span;
                    let end = if self.peek().kind == TokenKind::Semi {
                        &self.peek().span
                    } else {
                        close
                    };
                    if name.span.loc.start.line == end.loc.end.line {
                        entry.removal = Span {
                            bytes: name.span.bytes.start..end.bytes.end,
                            loc: name.span.loc.start..end.loc.end,
                        };
                    }
                }
                let option_keys = (key == "options").then_some(dsl);
                Ok((key.clone(), Self::unique_object(entries, option_keys)?))
            }
            _ => Err(self.unexpected(name)),
        }
    }

    fn parse_statements(&self) -> Result<Dsl, ParseError> {
        let mut dsl = Dsl::default();
        while self.peek().kind != TokenKind::Eof {
            let stmt = self.parse_statement(&mut dsl)?;
            if self.peek().kind == TokenKind::Semi {
                self.skip();
            }
            dsl.entries.push(stmt);
        }
        Ok(dsl)
    }
}

/// Parse MoonPkg DSL input into ordered entries with JSON-shaped values.
/// Manifest conversion validates these entries and decodes their fields.
pub fn parse(input: &str) -> anyhow::Result<Dsl> {
    let parser = Parser {
        source: input,
        tokens: lexer::tokenize(input)?,
        index: Cell::new(0),
    };
    parser
        .parse_statements()
        .map_err(|e| anyhow!("Parsing error: {e}"))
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
        expect!["Parsing error: unexpected token name at line 1, column 1"]
            .assert_eq(&error.to_string());
    }

    #[test]
    fn missing_colon_after_a_quoted_key() {
        let error = parse(r#"options("猫" true)"#).unwrap_err();
        expect![[r#"Parsing error: unexpected token "猫" at line 1, column 9"#]]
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
        expect!["Parsing error: duplicate key `link` at line 1, column 21"]
            .assert_eq(&error.to_string());
    }
}
