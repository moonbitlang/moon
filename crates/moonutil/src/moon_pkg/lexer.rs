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

use super::{ManifestParser, Rule};
#[cfg(test)]
use expect_test::expect;
use pest::Parser as _;
use std::ops::Range;

/// One-based position in the manifest source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pos {
    /// LF and CRLF each start a new line.
    pub line: usize,
    /// Column in Unicode scalar values.
    pub column: usize,
}

impl Pos {
    pub(super) fn advance(&mut self, text: &str) {
        for ch in text.chars() {
            if ch == '\n' {
                self.line += 1;
                self.column = 1;
            } else {
                self.column += 1;
            }
        }
    }
}

/// Half-open range in source coordinates.
pub type Loc = Range<Pos>;

/// The same half-open source range in UTF-8 bytes and in line/column coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub bytes: Range<usize>,
    pub loc: Loc,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

#[derive(Debug, PartialEq, Clone)]
pub enum TokenKind {
    Cfg,
    LBracket,
    RBracket,
    Comma,
    Colon,
    LBrace,
    RBrace,
    LParen,
    RParen,
    Equal,
    Semi,
    Star,
    True,
    False,
    For,
    String(String),
    Int(String),
    Ident(String),
    As,
    Import,
    PackageName(String),
    Eof,
}

pub(super) fn decode_string(quoted: &str, start: usize) -> Result<String, Range<usize>> {
    let inner = &quoted[1..quoted.len() - 1];
    let content_start = start + 1;
    let content_end = content_start + inner.len();
    let mut value = String::with_capacity(inner.len());
    let mut chars = inner.char_indices();
    while let Some((index, ch)) = chars.next() {
        if ch != '\\' {
            value.push(ch);
            continue;
        }
        let slash = content_start + index;
        let (_, escape) = chars.next().ok_or(slash..content_end)?;
        value.push(match escape {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'f' => '\x0c',
            'b' => '\x08',
            '\\' | '"' | '/' => escape,
            'u' => {
                let (last, digit) = chars.nth(3).ok_or(slash..content_end)?;
                let end = last + digit.len_utf8();
                u32::from_str_radix(&inner[index + 2..end], 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or(slash..content_start + end)?
            }
            _ => return Err(slash..slash + 1 + escape.len_utf8()),
        });
    }
    Ok(value)
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LexErrorKind {
    #[error("unrecognized token")]
    UnrecognizedToken,
    #[error("unterminated string literal")]
    UnterminatedString,
    #[error("cannot decode string escape")]
    StringEscape,
}

#[derive(Debug, thiserror::Error)]
#[error("{kind} at line {}, column {}", loc.start.line, loc.start.column)]
pub struct LexError {
    pub kind: LexErrorKind,
    pub bytes: Range<usize>,
    pub loc: Loc,
}

pub fn tokenize(input: &str) -> Result<Vec<Token>, LexError> {
    let mut tokens = Vec::new();
    let mut pos = Pos { line: 1, column: 1 };
    let mut offset = 0;
    let stream = ManifestParser::parse(Rule::tokens, input)
        .expect("the token grammar accepts unknown characters")
        .next()
        .unwrap();
    for pair in stream.into_inner() {
        let span = pair.as_span();
        let bytes = span.start()..span.end();
        let text = pair.as_str();
        let kind = match pair.as_rule() {
            Rule::cfg_kw => Ok(TokenKind::Cfg),
            Rule::import_kw => Ok(TokenKind::Import),
            Rule::as_kw => Ok(TokenKind::As),
            Rule::for_kw => Ok(TokenKind::For),
            Rule::true_kw => Ok(TokenKind::True),
            Rule::false_kw => Ok(TokenKind::False),
            Rule::lbracket => Ok(TokenKind::LBracket),
            Rule::rbracket => Ok(TokenKind::RBracket),
            Rule::lbrace => Ok(TokenKind::LBrace),
            Rule::rbrace => Ok(TokenKind::RBrace),
            Rule::lparen => Ok(TokenKind::LParen),
            Rule::rparen => Ok(TokenKind::RParen),
            Rule::comma => Ok(TokenKind::Comma),
            Rule::colon => Ok(TokenKind::Colon),
            Rule::equal => Ok(TokenKind::Equal),
            Rule::semi => Ok(TokenKind::Semi),
            Rule::star => Ok(TokenKind::Star),
            Rule::ident => Ok(TokenKind::Ident(text.into())),
            Rule::integer => Ok(TokenKind::Int(text.into())),
            Rule::alias => Ok(TokenKind::PackageName(text[1..].into())),
            Rule::string => decode_string(text, bytes.start)
                .map(TokenKind::String)
                .map_err(|range| (LexErrorKind::StringEscape, range)),
            Rule::unfinished_string => {
                Err((LexErrorKind::UnterminatedString, bytes.end..bytes.end))
            }
            Rule::unknown => Err((LexErrorKind::UnrecognizedToken, bytes.clone())),
            Rule::EOI => Ok(TokenKind::Eof),
            _ => unreachable!("unexpected terminal {:?}", pair.as_rule()),
        };
        let (kind, bytes) = match kind {
            Ok(kind) => (Ok(kind), bytes),
            Err((error, range)) => (Err(error), range),
        };
        pos.advance(&input[offset..bytes.start]);
        let start = pos;
        pos.advance(&input[bytes.clone()]);
        let loc = start..pos;
        offset = bytes.end;
        match kind {
            Ok(kind) => tokens.push(Token {
                kind,
                span: Span { bytes, loc },
            }),
            Err(kind) => return Err(LexError { kind, bytes, loc }),
        }
    }
    Ok(tokens)
}

#[cfg(test)]
fn describe_tokens(input: &str) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    for Token { kind, span } in tokenize(input).unwrap() {
        writeln!(text, "{kind:?} {:?}", span.bytes).unwrap();
    }
    text
}

#[test]
fn tokenize_test() {
    let input = r#"import {
  "path/to/pkg1" as @path/alias,
  "path/to/pkg2" as @alias,
}

import {
  "path/to/pkg1",
} for "test"

warnings = "-fragile_match+all@deprecated_syntax"

options(
  "is_main": true,
  formatter: {
    "ignore": [
      "file1.mbt",
    ],
  },
)

  "#;
    expect![[r#"
        Import 0..6
        LBrace 7..8
        String("path/to/pkg1") 11..25
        As 26..28
        PackageName("path/alias") 29..40
        Comma 40..41
        String("path/to/pkg2") 44..58
        As 59..61
        PackageName("alias") 62..68
        Comma 68..69
        RBrace 70..71
        Import 73..79
        LBrace 80..81
        String("path/to/pkg1") 84..98
        Comma 98..99
        RBrace 100..101
        For 102..105
        String("test") 106..112
        Ident("warnings") 114..122
        Equal 123..124
        String("-fragile_match+all@deprecated_syntax") 125..163
        Ident("options") 165..172
        LParen 172..173
        String("is_main") 176..185
        Colon 185..186
        True 187..191
        Comma 191..192
        Ident("formatter") 195..204
        Colon 204..205
        LBrace 206..207
        String("ignore") 212..220
        Colon 220..221
        LBracket 222..223
        String("file1.mbt") 230..241
        Comma 241..242
        RBracket 247..248
        Comma 248..249
        RBrace 252..253
        Comma 253..254
        RParen 255..256
        Eof 260..260
    "#]]
    .assert_eq(&describe_tokens(input));
}

#[test]
fn tokenize_package_name_with_dash() {
    let tokens = tokenize(r#"import { "path/to/pkg" @pkg-A }"#).unwrap();
    assert!(matches!(
        &tokens[3].kind,
        TokenKind::PackageName(alias) if alias == "pkg-A"
    ));
}

#[test]
fn tokenize_import_all_alias() {
    let tokens = tokenize(r#"import { "path/to/pkg" * }"#).unwrap();
    assert!(matches!(&tokens[3].kind, TokenKind::Star));
}

#[test]
fn test_comment_lexing() {
    // Single-line comments should be skipped
    let input = r#"
    // this is a comment
    import // another comment
    "pkg" // trailing comment
    "#;
    expect![[r#"
        Import 30..36
        String("pkg") 60..65
        Eof 90..90
    "#]]
    .assert_eq(&describe_tokens(input));

    // Comments between tokens
    let input = r#"import // comment
    "pkg""#;
    expect![[r#"
        Import 0..6
        String("pkg") 22..27
        Eof 27..27
    "#]]
    .assert_eq(&describe_tokens(input));
}

#[test]
fn test_escape_sequences() {
    // Test all escape sequences: \n \t \r \f \b \\ \" \/ \uXXXX
    let input = r#""\n\t\f\b\r\\\"\/""#;
    expect![[r#"
        String("\n\t\u{c}\u{8}\r\\\"/") 0..18
        Eof 18..18
    "#]]
    .assert_eq(&describe_tokens(input));

    // Test unicode escape \uXXXX
    let input = r#""\u0041\u2665\uFFFF""#;
    expect![[r#"
        String("A♥\u{ffff}") 0..20
        Eof 20..20
    "#]]
    .assert_eq(&describe_tokens(input));

    // Test invalid escape sequence should fail
    let input = r#""invalid\x""#;
    assert!(tokenize(input).is_err());
}

#[test]
fn tokenize_preserves_integer_lexemes() {
    let tokens = tokenize("18446744073709551616").unwrap();
    assert!(matches!(
        &tokens[0].kind,
        TokenKind::Int(value) if value == "18446744073709551616"
    ));
}

#[test]
fn lexical_errors_report_source_positions() {
    for (source, highlighted, expected) in [
        (
            "// 注释\r\n  \"😀\\",
            "",
            "unterminated string literal at line 2, column 6",
        ),
        (
            "true // header\r\n  \"é\\q\"",
            r"\q",
            "cannot decode string escape at line 2, column 5",
        ),
        (
            r#""é\u12""#,
            r"\u12",
            "cannot decode string escape at line 1, column 3",
        ),
        (
            r#""é\u000猫""#,
            r"\u000猫",
            "cannot decode string escape at line 1, column 3",
        ),
        ("// hi\n  ?", "?", "unrecognized token at line 2, column 3"),
    ] {
        let error = tokenize(source).unwrap_err();
        assert_eq!(error.to_string(), expected);
        assert_eq!(&source[error.bytes], highlighted);
    }
}

#[test]
fn source_spans_cover_unicode_and_trailing_trivia() {
    let source = "// 注\r\n\"😀\\n\né\"  // 末尾\r\n\t";
    let tokens = tokenize(source).unwrap();
    let [string, eof] = tokens.as_slice() else {
        panic!("expected a string and EOF")
    };
    assert_eq!(&source[string.span.bytes.clone()], "\"😀\\n\né\"");
    assert_eq!(string.kind, TokenKind::String("😀\n\né".into()));
    assert_eq!(
        string.span.loc,
        Pos { line: 2, column: 1 }..Pos { line: 3, column: 3 }
    );
    let end = Pos { line: 4, column: 2 };
    assert_eq!(eof.span.bytes, source.len()..source.len());
    assert_eq!(eof.span.loc, end..end);
}
