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

use crate::source::Span;

impl chumsky::span::Span for Span {
    type Context = ();
    type Offset = usize;

    fn new((): (), bytes: std::ops::Range<Self::Offset>) -> Self {
        Self { bytes }
    }

    fn context(&self) {}

    fn start(&self) -> Self::Offset {
        self.bytes.start
    }

    fn end(&self) -> Self::Offset {
        self.bytes.end
    }
}

pub type Located<T> = chumsky::span::Spanned<T, Span>;

impl<T> chumsky::span::WrappingSpan<T> for Span {
    type Spanned = Located<T>;

    fn make_wrapped(self, inner: T) -> Located<T> {
        Located::new(inner, self)
    }

    fn inner_of(node: &Located<T>) -> &T {
        &node.inner
    }

    fn span_of(node: &Located<T>) -> &Self {
        &node.span
    }
}

#[derive(Debug)]
pub enum Declaration {
    Assign {
        key: Located<String>,
        value: Located<Expr>,
    },
    Call {
        key: Located<String>,
        args: Vec<Field>,
    },
    Import {
        conditions: Vec<Located<CfgAttribute>>,
        keyword: Span,
        kind: Option<Located<String>>,
        items: Vec<Located<ImportItem>>,
    },
}

#[derive(Debug)]
pub enum Expr {
    Bool(bool),
    String(String),
    Integer(String),
    Array(Vec<Located<Expr>>),
    Object(Vec<Field>),
}

#[derive(Debug)]
pub struct Field {
    pub key: Located<String>,
    pub value: Located<Expr>,
    /// A fix that removes this field may also remove its separator.
    pub comma: Option<Span>,
}

#[derive(Debug)]
pub struct CfgAttribute {
    pub condition: Located<CfgExpr>,
}

#[derive(Debug)]
pub enum CfgExpr {
    Bool(bool),
    Target(Located<String>),
    Call {
        op: Located<CfgOp>,
        args: Vec<Located<CfgExpr>>,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum CfgOp {
    All,
    Any,
    Not,
}

#[derive(Debug)]
pub struct ImportItem {
    pub path: Located<String>,
    pub alias: Option<Located<String>>,
}

/// Source ranges of the names written in one import item.
#[derive(Debug, Clone)]
pub(crate) struct ImportSpans {
    pub path: Span,
    pub alias: Option<Span>,
}

/// Source ranges for a declaration or a member decoded as a package setting.
#[derive(Debug)]
pub(crate) struct FieldLocation {
    pub name: String,
    pub key: Span,
    /// The right-hand expression for an assignment or member.
    pub value: Option<Span>,
    /// Removing an option includes its following comma, or its whole single-entry declaration.
    pub removal: Option<Span>,
    /// Import declarations in item order, including repeated paths under different conditions.
    pub imports: Vec<ImportSpans>,
}

/// TODO: Drop this projection when all manifest decoders consume located declarations directly.
#[derive(Debug, Default)]
pub struct Dsl {
    pub(super) entries: Vec<(String, serde_json_lenient::Value)>,
    pub(crate) field_locations: Vec<FieldLocation>,
    /// Written rule names in decode order, for repeated declarations or a single option array.
    pub(crate) rule_names: Vec<Span>,
    /// Only rule references, skipping tasks with an inline command.
    pub(crate) dev_build_rules: Vec<Span>,
    pub(crate) native_stubs: Vec<Span>,
    /// Written `exports` keys by backend, before link settings are decoded.
    pub(crate) link_exports: std::collections::BTreeMap<String, Span>,
}

impl Dsl {
    /// Declaration and package-setting keys in source order. Repeated declarations
    /// retain separate spans. Import entries point to the `import` keyword, including after `#cfg`.
    pub fn field_keys(&self) -> impl Iterator<Item = (&str, &Span)> {
        self.field_locations
            .iter()
            .map(|field| (field.name.as_str(), &field.key))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &serde_json_lenient::Value)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }
}
