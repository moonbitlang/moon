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
