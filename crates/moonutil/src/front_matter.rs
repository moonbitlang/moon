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

use std::{ops::Range, path::Path, sync::Arc};

use anyhow::Context;
use indexmap::IndexMap;

use crate::{
    constants::DOT_MBT_DOT_MD,
    diagnostic::INVALID_MOON_PKG_CONFIG,
    manifest::{ManifestFieldError, ManifestFieldLabel},
    moon_pkg,
    package::{Import, ImportSource},
    source::{SourceLocation, SourceText, Span},
};

#[derive(Debug, serde::Deserialize)]
pub struct MbtMdHeader {
    pub moonbit: Option<MbtMdSection>,
}

#[derive(Debug, serde::Deserialize, Default)]
pub struct MbtMdSection {
    pub deps: Option<IndexMap<String, crate::dependency::SourceDependencyInfo>>,
    pub import: Option<crate::package::PkgJSONImport>,
    pub backend: Option<String>,
}

pub fn parse_front_matter_config(single_file_path: &Path) -> anyhow::Result<Option<MbtMdHeader>> {
    let single_file_string = single_file_path.display().to_string();
    let front_matter_config: Option<MbtMdHeader> = if single_file_string.ends_with(DOT_MBT_DOT_MD) {
        let content = std::fs::read_to_string(single_file_path)?;
        let pattern = regex::Regex::new(r"(?s)^---\s*\n((?:[^\n]+\n)*?)---\s*\n")?;
        if let Some(cap) = pattern.captures(&content) {
            let yaml_content = cap.get(1).unwrap().as_str();
            let config: MbtMdHeader = serde_yaml::from_str(yaml_content).map_err(|e| {
                anyhow::anyhow!("Failed to parse front matter in markdown file: {}", e)
            })?;

            Some(config)
        } else {
            None
        }
    } else {
        None
    };
    Ok(front_matter_config)
}

/// Script declarations share the `moon.pkg` grammar. Permission values stay
/// untyped until Moonrun selects the effective policy, so an overridden policy
/// need not satisfy the runtime's permission schema.
#[derive(Debug, Default)]
pub struct MbtxFrontMatter {
    pub imports: Vec<Import>,
    pub warn_list: Option<String>,
    pub permission: Option<serde_json_lenient::Value>,
}

impl MbtxFrontMatter {
    pub fn from_file(path: &Path) -> anyhow::Result<Self> {
        let content = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read .mbtx file `{}`", path.display()))?;
        Self::parse(&content, path)
            .with_context(|| format!("invalid .mbtx front matter in `{}`", path.display()))
    }

    /// Decode declarations with positions in the original source. The logical
    /// filename need not exist; this entry point does not read the filesystem.
    pub fn parse(content: &str, path: &Path) -> anyhow::Result<Self> {
        use ManifestFieldLabel::{Key, Value};

        let source_text = SourceText::shared(content);
        let error = |message, declarations| ManifestFieldError {
            error_code: INVALID_MOON_PKG_CONFIG,
            message,
            path: path.to_owned(),
            source_text: Some(Arc::clone(&source_text)),
            declarations,
        };
        let syntax = |message, span| error(message, vec![(ManifestFieldLabel::Syntax, span)]);
        let parse_error = |err: moon_pkg::ParseError| syntax(err.to_string(), err.span().clone());
        let (front_matter, body) = extract_mbtx_front_matter(content).map_err(|opening| {
            syntax(
                "Unterminated .mbtx front matter: expected a closing `---` line.".into(),
                opening,
            )
        })?;
        let mut header = Self::default();
        let mut warnings = None;
        let mut permission = None;
        // TODO: Remove the legacy prelude parser when imports outside front matter
        // are retired. It also supports old imports following a permission header.
        let legacy_import = extract_mbtx_import_source(&content[body.clone()])
            .map(|range| body.start + range.start..body.start + range.end)
            .unwrap_or(body.start..body.start);
        for (region, is_front_matter) in [(front_matter, true), (legacy_import, false)] {
            let tokens = moon_pkg::tokenize(&content[region.clone()], region.start)
                .map_err(|err| syntax(err.kind.to_string(), err.span))?;
            let declarations = moon_pkg::parse_tokens(content, tokens).map_err(parse_error)?;
            // Lowering discards the modifier spans. Report the first unsupported
            // import in declaration order, after the grammar has been validated.
            let unsupported = declarations.iter().find_map(|decl| {
                let moon_pkg::Declaration::Import {
                    keyword,
                    kind,
                    conditions,
                    items,
                } = &decl.inner
                else {
                    return None;
                };
                if let Some(kind) = kind {
                    return Some((
                        keyword.clone(),
                        kind.span.clone(),
                        "`test-import` and `wbtest-import` are not supported in .mbtx front matter",
                    ));
                }
                // An empty import has no targets to resolve.
                if !items.is_empty()
                    && let Some(cfg) = conditions.first()
                {
                    return Some((
                        keyword.clone(),
                        cfg.span.clone(),
                        "Conditional imports are only supported in moon.pkg.",
                    ));
                }
                None
            });
            let parsed = moon_pkg::lower_declarations(&content[..region.end], declarations)
                .map_err(parse_error)?;
            // Script declarations have one location each. Package-only groups
            // with nested settings are rejected at the group name.
            for ((key, value), field) in parsed.iter().zip(&parsed.field_locations) {
                debug_assert_eq!(key, field.name);
                if let Some((keyword, span, message)) = &unsupported
                    && keyword == &field.key
                {
                    return Err(syntax((*message).into(), span.clone()).into());
                }
                let slot = match key {
                    "import" => {
                        let imports = serde_json_lenient::from_value::<Vec<Import>>(value.clone())?;
                        debug_assert_eq!(imports.len(), field.imports.len());
                        for (mut import, span) in imports.into_iter().zip(&field.imports) {
                            let (Import::Simple(import_path)
                            | Import::Alias {
                                path: import_path, ..
                            }) = &mut import;
                            import_path.source = Some(Arc::new(ImportSource {
                                location: SourceLocation {
                                    file: path.to_owned(),
                                    source_text: Some(Arc::clone(&source_text)),
                                    span: Some(span.path.clone()),
                                },
                                alias: span.alias.clone(),
                                import_all: span.import_all.clone(),
                            }));
                            header.imports.push(import);
                        }
                        continue;
                    }
                    "warnings" if is_front_matter => &mut warnings,
                    "permission" => &mut permission,
                    _ => {
                        return Err(error(
                            format!("Unexpected key `{key}` in .mbtx front matter."),
                            vec![(Key(key.into()), field.key.clone())],
                        )
                        .into());
                    }
                };
                if let Some((_, first, _)) =
                    slot.replace((value.clone(), field.key.clone(), field.value.clone()))
                {
                    return Err(error(
                        format!("Duplicate `{key}` declaration in .mbtx front matter."),
                        vec![
                            (Key(key.into()), field.key.clone()),
                            (Key(key.into()), first),
                        ],
                    )
                    .into());
                }
            }
        }
        header.permission = permission.map(|(value, _, _)| value);
        if let Some((value, key, span)) = warnings {
            header.warn_list = crate::manifest::decode_warnings(value, ".mbtx front matter")
                .map_err(|err| {
                    error(
                        err.to_string(),
                        vec![(Value("warnings".into()), span.unwrap_or(key))],
                    )
                })?;
        }
        Ok(header)
    }
}

/// Compiler front matter fences contain at least three hyphens; the opening
/// and closing lengths need not match. Ranges always address the original input.
fn extract_mbtx_front_matter(source: &str) -> Result<(Range<usize>, Range<usize>), Span> {
    let content = source.strip_prefix('\u{feff}').unwrap_or(source);
    // A shebang belongs on the first line. Strip it before looking for either
    // front matter or the legacy import prelude, without changing source files.
    let content = if content.starts_with("#!") {
        content.split_once('\n').map_or("", |(_, rest)| rest)
    } else {
        content
    };
    let trimmed = content.trim_start();
    let mut lines = trimmed.split_inclusive('\n');
    let Some(first) = lines.next().filter(|line| {
        let delimiter = line.trim();
        delimiter.len() >= 3 && delimiter.bytes().all(|byte| byte == b'-')
    }) else {
        return Ok((0..0, source.len() - content.len()..source.len()));
    };
    let opening = source.len() - trimmed.len();
    let start = opening + first.len();
    let mut end = start;
    for line in lines {
        let delimiter = line.trim();
        if delimiter.len() >= 3 && delimiter.bytes().all(|byte| byte == b'-') {
            return Ok((start..end, end + line.len()..source.len()));
        }
        end += line.len();
    }
    Err(Span {
        bytes: opening..opening + first.trim_end().len(),
    })
}

fn extract_mbtx_import_source(content: &str) -> Option<Range<usize>> {
    static IMPORT_BLOCK_RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let import_block_re = IMPORT_BLOCK_RE.get_or_init(|| {
        regex::Regex::new(
            r"(?ms)\A(?:(?:[ \t]*//[^\n]*|[ \t]*)\r?\n)*(?P<import>[ \t]*import[ \t]*\{.*?\}[^\n]*(?:\r?\n)?)",
        )
        .expect("valid .mbtx import-block regex")
    });
    import_block_re
        .captures(content)
        .and_then(|captures| captures.name("import"))
        .map(|import| import.range())
}

#[cfg(test)]
mod tests {
    use super::{MbtxFrontMatter, extract_mbtx_front_matter, extract_mbtx_import_source};

    fn parse(content: &str) -> anyhow::Result<MbtxFrontMatter> {
        MbtxFrontMatter::parse(content, std::path::Path::new("script.mbtx"))
    }

    #[test]
    fn import_sources_retain_script_coordinates_and_spelling() {
        use crate::source::Pos;
        let original = "#!/usr/bin/env moonx\n---\nimport { \"moonbitlang/core/internal/hidden\" }\n---\nfn main {}\n";
        for (source, bytes) in [
            (original.to_owned(), 34..68),
            (original.replace('\n', "\r\n"), 36..70),
            (
                format!("\u{feff}{}", original.replace('\n', "\r\n")),
                39..73,
            ),
        ] {
            let header = parse(&source).unwrap();
            let origin = header.imports[0].path().source.as_ref().unwrap();
            assert_eq!(origin.location.file, std::path::Path::new("script.mbtx"));
            let span = origin.location.span.as_ref().unwrap();
            assert_eq!(span.bytes, bytes);
            assert_eq!(
                span.loc(&source),
                Pos {
                    line: 3,
                    column: 10
                }..Pos {
                    line: 3,
                    column: 44
                }
            );
            assert_eq!(
                &source[span.bytes.clone()],
                r#""moonbitlang/core/internal/hidden""#
            );
        }

        let source = r#"---
permission(env: { "猫": true }); import { "example/lib@1.2.3/\u0068idden" @name }
---
// Legacy prelude: the same decoded import is a separate occurrence.
import { "example/lib@1.2.3/hidden" }
fn main {}
"#;
        let header = parse(source).unwrap();
        let first = header.imports[0].path().source.as_ref().unwrap();
        let second = header.imports[1].path().source.as_ref().unwrap();
        let span = first.location.span.as_ref().unwrap();
        assert_eq!(
            span.loc(source),
            Pos {
                line: 2,
                column: 42
            }..Pos {
                line: 2,
                column: 73
            }
        );
        assert_eq!(
            &source[span.bytes.clone()],
            r#""example/lib@1.2.3/\u0068idden""#
        );
        assert_eq!(
            &source[first.alias.as_ref().unwrap().bytes.clone()],
            "@name"
        );
        assert_eq!(header.imports[0].get_path(), header.imports[1].get_path());
        assert_eq!(
            second.location.span.as_ref().unwrap().loc(source).start,
            Pos {
                line: 5,
                column: 10
            }
        );
        assert_ne!(first.location.span, second.location.span);
    }

    #[test]
    fn parses_script_declarations_using_moon_pkg_grammar() {
        let header = parse(
            r#"---
// Import a package and configure its use in the script.
import { "moonbitlang/core/env" @env }
warnings = "+missing_doc-unused_value"
permission(
  env: { "set": { "MODE": "embedded" } },
  fs: { "read": ["."], "write": [] },
  process: { "spawn": true },
)
---
fn main {}
"#,
        )
        .unwrap();
        assert_eq!(header.imports.len(), 1);
        assert_eq!(header.imports[0].get_path(), "moonbitlang/core/env");
        assert_eq!(
            header.warn_list.as_deref(),
            Some("+missing_doc-unused_value")
        );
        assert_eq!(
            header.permission.unwrap(),
            serde_json_lenient::json!({
                "env": { "set": { "MODE": "embedded" } },
                "fs": { "read": ["."], "write": [] },
                "process": { "spawn": true },
            })
        );
    }

    #[test]
    fn combines_front_matter_and_legacy_imports_in_source_order() {
        let header = parse(
            r#"---
import { "example/lib/first" }
permission()
import { "example/lib/second" }
---
import { "example/lib/third" }
fn main {}
"#,
        )
        .unwrap();
        assert_eq!(
            header
                .imports
                .iter()
                .map(|import| import.get_path())
                .collect::<Vec<_>>(),
            [
                "example/lib/first",
                "example/lib/second",
                "example/lib/third"
            ]
        );
    }

    #[test]
    fn supports_compiler_front_matter_fences() {
        for (opening, closing) in [("---", "---"), ("----", "----"), ("-----", "---")] {
            let source = format!("{opening}\npermission()\n{closing}\nfn main {{}}\n");
            let header = parse(&source).unwrap();
            assert!(header.permission.is_some(), "header: {source}");
        }
    }

    #[test]
    fn supports_crlf_bom_empty_and_permission_only_headers() {
        let header = parse("\u{feff}\r\n---\r\npermission()\r\n---\r\nfn main {}\r\n").unwrap();
        assert!(header.imports.is_empty());
        assert_eq!(header.permission.unwrap(), serde_json_lenient::json!({}));
        for source in ["---\n---", "fn main {}", "// ordinary comment\nfn main {}"] {
            let header = parse(source).unwrap();
            assert!(header.imports.is_empty());
            assert!(header.permission.is_none());
        }
    }

    #[test]
    fn supports_a_shebang_before_front_matter_or_legacy_imports() {
        for (bom, newline) in [("", "\n"), ("", "\r\n"), ("\u{feff}", "\n")] {
            for declarations in [
                "---\nimport { \"moonbitlang/core/env\" }\npermission()\n---\n",
                "import { \"moonbitlang/core/env\" }\n",
            ] {
                let source = format!("{bom}#!/usr/bin/env moonx\n\n{declarations}fn main {{}}\n")
                    .replace('\n', newline);
                let header = parse(&source).unwrap();
                assert_eq!(header.imports.len(), 1);
                assert_eq!(header.imports[0].get_path(), "moonbitlang/core/env");
                assert_eq!(
                    header.permission.is_some(),
                    !declarations.starts_with("import")
                );
            }
        }
    }

    #[test]
    fn only_skips_a_shebang_on_the_first_line() {
        for source in [
            "\n#!/usr/bin/env moonx\n---\npermission()\n---\n",
            "// comment\n#!/usr/bin/env moonx\n---\npermission()\n---\n",
        ] {
            assert_eq!(
                extract_mbtx_front_matter(source).unwrap(),
                (0..0, 0..source.len())
            );
        }
        let header = parse("#!/usr/bin/env moonx").unwrap();
        assert!(header.imports.is_empty());
        assert!(header.permission.is_none());
    }

    #[test]
    fn leaves_permission_schema_validation_to_the_runtime() {
        let header = parse("---\npermission(env: true)\n---\n").unwrap();
        assert_eq!(
            header.permission.unwrap(),
            serde_json_lenient::json!({"env": true})
        );
    }

    #[test]
    fn rejects_invalid_headers() {
        for (source, message) in [
            ("---\npermission()", "Unterminated .mbtx front matter"),
            (
                "---\npermission()\npermission()\n---",
                "Duplicate `permission`",
            ),
            ("---\npolicy()\n---", "Unexpected key `policy`"),
            ("---\noptions()\n---", "Unexpected key `options`"),
            ("import {} warnings = \"-2\"\n", "Unexpected key `warnings`"),
            (
                "---\nwarnings = 123\n---",
                "`warnings` in .mbtx front matter must be a string",
            ),
            (
                "---\nwarnings = \"\"\nwarnings = \"-2\"\n---",
                "Duplicate `warnings`",
            ),
            (
                "---\nimport {} for \"test\"\n---",
                "`test-import` and `wbtest-import`",
            ),
            (
                "---\n#cfg(target = \"wasm\") import { \"a/b\" }\n---",
                "Conditional imports",
            ),
        ] {
            let error = parse(source).unwrap_err();
            assert!(error.to_string().contains(message), "{error}");
        }
        assert!(parse("---\npermission(env: [)\n---").is_err());
    }

    #[test]
    fn empty_warning_list_uses_package_defaults() {
        let header = parse("---\nwarnings = \"\"\n---").unwrap();
        assert_eq!(header.warn_list, None);
    }

    #[test]
    fn body_delimiters_and_comments_are_not_front_matter() {
        assert_eq!(
            extract_mbtx_front_matter("fn main {}\n---\npermission()\n---")
                .unwrap()
                .0,
            0..0
        );
        assert!(
            parse("// ordinary comment\nfn main {}")
                .unwrap()
                .permission
                .is_none()
        );
    }

    #[test]
    fn policy_comments_do_not_declare_permissions() {
        for policy in ["// policy: {}", "// policy:\n//   env: ["] {
            let source = format!(
                "---\nimport {{ \"moonbitlang/core/env\" }}\n---\n{policy}\nfn main {{}}\n"
            );
            let header = parse(&source).unwrap();
            assert_eq!(header.imports.len(), 1);
            assert!(header.permission.is_none());

            let source = format!("---\npermission()\n---\n{policy}\nfn main {{}}\n");
            let header = parse(&source).unwrap();
            assert_eq!(header.permission, Some(serde_json_lenient::json!({})));
        }
    }

    #[test]
    fn extract_mbtx_import_source_returns_none_without_import() {
        let input = "fn main { println(\"ok\") }\n";
        assert_eq!(
            extract_mbtx_import_source(input).map(|range| &input[range]),
            None
        );
    }

    #[test]
    fn extract_mbtx_import_source_supports_crlf() {
        let input = "import {\r\n  \"a/b@0.1.0/c\",\r\n}\r\n\r\nfn main {}\r\n";
        assert_eq!(
            extract_mbtx_import_source(input).map(|range| &input[range]),
            Some("import {\r\n  \"a/b@0.1.0/c\",\r\n}\r\n")
        );
    }

    #[test]
    fn extract_mbtx_import_source_stops_before_doc_comment_sentinel() {
        let input = "import {\n  \"a/b@0.1.0/c\",\n}\n///|\nfn main {}\n";
        assert_eq!(
            extract_mbtx_import_source(input).map(|range| &input[range]),
            Some("import {\n  \"a/b@0.1.0/c\",\n}\n")
        );
    }

    #[test]
    fn extract_mbtx_import_source_stops_before_pub_sentinel() {
        let input = "import {\n  \"a/b@0.1.0/c\",\n}\npub fn main {}\n";
        assert_eq!(
            extract_mbtx_import_source(input).map(|range| &input[range]),
            Some("import {\n  \"a/b@0.1.0/c\",\n}\n")
        );
    }

    #[test]
    fn extract_mbtx_import_source_only_returns_first_import_statement() {
        let input = r#"import {
  "a/b@0.1.0/c",
}
import {
  "x/y@1.2.3",
}
"#;
        assert_eq!(
            extract_mbtx_import_source(input).map(|range| &input[range]),
            Some("import {\n  \"a/b@0.1.0/c\",\n}\n")
        );
    }

    #[test]
    fn extract_mbtx_import_source_finds_import_after_leading_comment() {
        let input = "// leading comment\nimport {\n  \"a/b@0.1.0/c\",\n}\nfn main {}\n";
        assert_eq!(
            extract_mbtx_import_source(input).map(|range| &input[range]),
            Some("import {\n  \"a/b@0.1.0/c\",\n}\n")
        );
    }
}
