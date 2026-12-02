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

use super::lexer::Span;

use super::{ManifestParser, Pos, Rule, TokenKind, tokenize};
use pest::{Parser as _, error::InputLocation, iterators::Pair};

/// A matched grammar rule. Text borrows the input; both coordinates are owned.
/// Children are in source order, including repeated object keys and declarations.
#[derive(Debug)]
pub struct SyntaxNode<'src> {
    pub rule: Rule,
    pub text: &'src str,
    pub span: Span,
    pub children: Vec<Self>,
}

impl SyntaxNode<'_> {
    pub(super) fn error(&self, message: impl std::fmt::Display) -> anyhow::Error {
        let pos = self.span.loc.start;
        anyhow::anyhow!(
            "Parsing error: {message} at line {}, column {}",
            pos.line,
            pos.column
        )
    }

    pub(super) fn unexpected(&self) -> anyhow::Error {
        self.error(format_args!("unexpected token {}", self.text))
    }
}

struct SourceCursor<'src> {
    source: &'src str,
    offset: usize,
    pos: Pos,
}

impl<'src> SourceCursor<'src> {
    fn advance(&mut self, end: usize) -> Pos {
        self.pos.advance(&self.source[self.offset..end]);
        self.offset = end;
        self.pos
    }

    // Successful pairs nest in source order. Visiting their endpoints in that
    // order computes every Unicode column with a single pass over the input.
    fn node(&mut self, pair: Pair<'src, Rule>) -> SyntaxNode<'src> {
        let rule = pair.as_rule();
        let raw = pair.as_span();
        let start = self.advance(raw.start());
        let children: Vec<_> = pair
            .into_inner()
            .filter(|child| match child.as_rule() {
                // Keep field separators for surgical edits. Parent spans already
                // cover their delimiters; grammar errors still name those tokens.
                Rule::comma => matches!(rule, Rule::object | Rule::arguments),
                Rule::lbracket
                | Rule::rbracket
                | Rule::lbrace
                | Rule::rbrace
                | Rule::lparen
                | Rule::rparen
                | Rule::equal
                | Rule::colon
                | Rule::EOI => false,
                _ => true,
            })
            .map(|child| self.node(child))
            .collect();
        let end = self.advance(raw.end());
        let mut span = Span {
            bytes: raw.start()..raw.end(),
            loc: start..end,
        };
        // pest skips trivia before an optional suffix, even when it is absent.
        // Delimited rules end at their closing delimiter; these rules end at
        // their last child (an alias, semicolon, import kind, etc.).
        if matches!(
            rule,
            Rule::statement
                | Rule::import_decl
                | Rule::conditional_import
                | Rule::import_item
                | Rule::predicate
                | Rule::misplaced_cfg
        ) && let Some(last) = children.last()
        {
            span.bytes.end = last.span.bytes.end;
            span.loc.end = last.span.loc.end;
        }
        SyntaxNode {
            rule,
            text: &self.source[span.bytes.clone()],
            span,
            children,
        }
    }
}

/// Parse the shared manifest grammar and retain the spelling and span of every
/// node. Field types, string escapes and target conditions are interpreted by
/// the manifest reader.
pub fn parse_syntax(source: &str) -> anyhow::Result<SyntaxNode<'_>> {
    let mut pairs = match ManifestParser::parse(Rule::document, source) {
        Ok(pairs) => pairs,
        Err(error) => {
            // A lexically invalid file has always reported its first lexical
            // error, even if it follows an earlier malformed declaration.
            let tokens = tokenize(source)?;
            let offset = match error.location {
                InputLocation::Pos(pos) | InputLocation::Span((pos, _)) => pos,
            };
            let token = tokens
                .iter()
                .find(|t| t.span.bytes.end > offset)
                .unwrap_or_else(|| tokens.last().unwrap());
            let pos = token.span.loc.start;
            let message = match token.kind {
                TokenKind::Cfg => "`#cfg` can only be used before an import block".to_owned(),
                TokenKind::Eof => "unexpected token <EOF>".to_owned(),
                _ => format!("unexpected token {}", &source[token.span.bytes.clone()]),
            };
            anyhow::bail!(
                "Parsing error: {message} at line {}, column {}",
                pos.line,
                pos.column
            )
        }
    };
    let mut cursor = SourceCursor {
        source,
        offset: 0,
        pos: Pos { line: 1, column: 1 },
    };
    let tree = cursor.node(pairs.next().expect("document is a non-silent rule"));
    if let Some(attribute) = tree
        .children
        .iter()
        .map(|stmt| &stmt.children[0])
        .find(|decl| decl.rule == Rule::misplaced_cfg)
    {
        tokenize(source)?;
        return Err(attribute.error("`#cfg` can only be used before an import block"));
    }
    Ok(tree)
}

#[derive(Debug)]
pub(crate) struct FieldKey {
    pub name: String,
    pub span: Span,
    /// Removing an option includes its following comma, or its whole single-entry declaration.
    pub removal: Option<Span>,
}

#[derive(Debug, Default)]
pub struct Dsl {
    pub(super) entries: Vec<(String, serde_json_lenient::Value)>,
    pub(crate) field_keys: Vec<FieldKey>,
}

impl Dsl {
    /// Top-level declaration keys and direct keys inside `options`, in source
    /// order. Repeated declarations retain separate spans. Import entries point
    /// to the `import` keyword, including when preceded by `#cfg`.
    pub fn field_keys(&self) -> impl Iterator<Item = (&str, &Span)> {
        self.field_keys
            .iter()
            .map(|field| (field.name.as_str(), &field.span))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &serde_json_lenient::Value)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_values_keep_their_source_spelling_and_both_coordinates() {
        let source = "// 注\r\nsettings = {\"猫\": [\"\\u0041\", 12]} // trailing\n";
        let tree = parse_syntax(source).unwrap();
        let statement = &tree.children[0];
        let assignment = &statement.children[0];
        let object = &assignment.children[1];
        let field = &object.children[0];
        let array = &field.children[1];
        let string = &array.children[0];
        for (node, rule, spelling) in [
            (
                statement,
                Rule::statement,
                r#"settings = {"猫": ["\u0041", 12]}"#,
            ),
            (object, Rule::object, r#"{"猫": ["\u0041", 12]}"#),
            (&field.children[0], Rule::string, r#""猫""#),
            (array, Rule::array, r#"["\u0041", 12]"#),
            (string, Rule::string, r#""\u0041""#),
            (&array.children[1], Rule::integer, "12"),
        ] {
            assert_eq!(node.rule, rule);
            assert_eq!(node.text, spelling);
            assert_eq!(&source[node.span.bytes.clone()], spelling);
        }
        assert_eq!(
            string.span.loc,
            Pos {
                line: 2,
                column: 19
            }..Pos {
                line: 2,
                column: 27
            }
        );
    }

    #[test]
    fn import_nodes_exclude_trivia_after_an_absent_suffix() {
        let source = "#cfg(true) import { \"a/b\" // note\n  , }  // another note\n";
        let tree = parse_syntax(source).unwrap();
        let guarded = &tree.children[0].children[0];
        let import = &guarded.children[1];
        let block = &import.children[1];
        assert_eq!(guarded.rule, Rule::conditional_import);
        assert_eq!(import.text, "import { \"a/b\" // note\n  , }");
        assert_eq!(block.children[0].text, "\"a/b\"");
    }
}
