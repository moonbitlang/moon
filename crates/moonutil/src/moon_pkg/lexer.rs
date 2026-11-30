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

#[cfg(test)]
use expect_test::expect;
use logos::{Lexer, Logos};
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
    fn advance(&mut self, text: &str) {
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

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    /// Half-open UTF-8 byte range for slicing the original input.
    pub bytes: Range<usize>,
    pub loc: Loc,
}

#[derive(Logos, Debug, PartialEq, Clone)]
// A string callback can point to the exact escape that failed. Logos uses None for an unmatched token.
#[logos(error = Option<Range<usize>>)]
#[logos(skip(r"\r?\n"))]
// A line comment consumes everything up to the first CR, LF, or EOF.
#[logos(skip(r"//[^\n\r]*", allow_greedy = true))]
#[logos(skip(r"[ \t\f]+"))]
pub enum TokenKind {
    #[token("#cfg")]
    Cfg,
    #[token("[")]
    LBracket,
    #[token("]")]
    RBracket,
    #[token(",")]
    Comma,
    #[token(":")]
    Colon,
    #[token("{")]
    LBrace,
    #[token("}")]
    RBrace,
    #[token("=")]
    Equal,
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,
    #[token(";")]
    Semi,
    #[token("*")]
    Star,
    #[token("true")]
    True,
    #[token("false")]
    False,
    #[token("for")]
    For,
    #[regex(r#""([^"\\]|\\.)*""#, decode_string)]
    String(String),
    #[regex(r"-?[0-9]+", |lex| lex.slice().to_owned())]
    Int(String),
    #[regex(r"[a-zA-Z_][a-zA-Z0-9_]*", |lex| lex.slice().to_owned())]
    Ident(String),
    #[token("as")]
    As,
    #[token("import")]
    Import,
    #[regex(
        r"@[a-zA-Z_][a-zA-Z0-9_-]*(/[a-zA-Z_][a-zA-Z0-9_-]*)*",
        |lex| lex.slice()[1..].to_owned()
    )]
    PackageName(String),
    Eof,
}

fn decode_string(lex: &mut Lexer<'_, TokenKind>) -> Result<String, Range<usize>> {
    let quoted = lex.slice();
    let inner = &quoted[1..quoted.len() - 1];
    let content_start = lex.span().start + 1;
    let content_end = lex.span().end - 1;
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
    // Passing EOF through the same cursor counts trailing whitespace and comments.
    let eof = (Ok(TokenKind::Eof), input.len()..input.len());
    for (matched, span) in TokenKind::lexer(input).spanned().chain([eof]) {
        let (kind, bytes) = match matched {
            Ok(kind) => (Ok(kind), span),
            Err(Some(escape)) => (Err(LexErrorKind::StringEscape), escape),
            Err(None) if input[span.clone()].starts_with('"') => {
                (Err(LexErrorKind::UnterminatedString), span.end..span.end)
            }
            Err(None) => (Err(LexErrorKind::UnrecognizedToken), span),
        };
        pos.advance(&input[offset..bytes.start]);
        let start = pos;
        pos.advance(&input[bytes.clone()]);
        let loc = start..pos;
        offset = bytes.end;
        match kind {
            Ok(kind) => tokens.push(Token { kind, bytes, loc }),
            Err(kind) => return Err(LexError { kind, bytes, loc }),
        }
    }
    Ok(tokens)
}

#[cfg(test)]
fn describe_tokens(input: &str) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    for Token { kind, bytes, loc } in tokenize(input).unwrap() {
        writeln!(
            text,
            "{kind:?} {bytes:?} {}:{}..{}:{}",
            loc.start.line, loc.start.column, loc.end.line, loc.end.column,
        )
        .unwrap();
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
        Import 0..6 1:1..1:7
        LBrace 7..8 1:8..1:9
        String("path/to/pkg1") 11..25 2:3..2:17
        As 26..28 2:18..2:20
        PackageName("path/alias") 29..40 2:21..2:32
        Comma 40..41 2:32..2:33
        String("path/to/pkg2") 44..58 3:3..3:17
        As 59..61 3:18..3:20
        PackageName("alias") 62..68 3:21..3:27
        Comma 68..69 3:27..3:28
        RBrace 70..71 4:1..4:2
        Import 73..79 6:1..6:7
        LBrace 80..81 6:8..6:9
        String("path/to/pkg1") 84..98 7:3..7:17
        Comma 98..99 7:17..7:18
        RBrace 100..101 8:1..8:2
        For 102..105 8:3..8:6
        String("test") 106..112 8:7..8:13
        Ident("warnings") 114..122 10:1..10:9
        Equal 123..124 10:10..10:11
        String("-fragile_match+all@deprecated_syntax") 125..163 10:12..10:50
        Ident("options") 165..172 12:1..12:8
        LParen 172..173 12:8..12:9
        String("is_main") 176..185 13:3..13:12
        Colon 185..186 13:12..13:13
        True 187..191 13:14..13:18
        Comma 191..192 13:18..13:19
        Ident("formatter") 195..204 14:3..14:12
        Colon 204..205 14:12..14:13
        LBrace 206..207 14:14..14:15
        String("ignore") 212..220 15:5..15:13
        Colon 220..221 15:13..15:14
        LBracket 222..223 15:15..15:16
        String("file1.mbt") 230..241 16:7..16:18
        Comma 241..242 16:18..16:19
        RBracket 247..248 17:5..17:6
        Comma 248..249 17:6..17:7
        RBrace 252..253 18:3..18:4
        Comma 253..254 18:4..18:5
        RParen 255..256 19:1..19:2
        Eof 260..260 21:3..21:3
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
        Import 30..36 3:5..3:11
        String("pkg") 60..65 4:5..4:10
        Eof 90..90 5:5..5:5
    "#]]
    .assert_eq(&describe_tokens(input));

    // Comments between tokens
    let input = r#"import // comment
    "pkg""#;
    expect![[r#"
        Import 0..6 1:1..1:7
        String("pkg") 22..27 2:5..2:10
        Eof 27..27 2:10..2:10
    "#]]
    .assert_eq(&describe_tokens(input));
}

#[test]
fn test_escape_sequences() {
    // Test all escape sequences: \n \t \r \f \b \\ \" \/ \uXXXX
    let input = r#""\n\t\f\b\r\\\"\/""#;
    expect![[r#"
        String("\n\t\u{c}\u{8}\r\\\"/") 0..18 1:1..1:19
        Eof 18..18 1:19..1:19
    "#]]
    .assert_eq(&describe_tokens(input));

    // Test unicode escape \uXXXX
    let input = r#""\u0041\u2665\uFFFF""#;
    expect![[r#"
        String("A♥\u{ffff}") 0..20 1:1..1:21
        Eof 20..20 1:21..1:21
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
            r#""é\q""#,
            r"\q",
            "cannot decode string escape at line 1, column 3",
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
    let source = "// 注\r\n\"😀\\n\"  // 末尾\r\n\t";
    let tokens = tokenize(source).unwrap();
    let [string, eof] = tokens.as_slice() else {
        panic!("expected a string and EOF")
    };
    assert_eq!(&source[string.bytes.clone()], r#""😀\n""#);
    assert_eq!(string.kind, TokenKind::String("😀\n".into()));
    assert_eq!(
        string.loc,
        Pos { line: 2, column: 1 }..Pos { line: 2, column: 6 }
    );
    let end = Pos { line: 3, column: 2 };
    assert_eq!(eof.loc, end..end);
    assert_eq!(eof.bytes, source.len()..source.len());
}
