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

use std::{
    collections::BTreeSet,
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::Context;
use serde::{Deserialize, Deserializer};

use crate::{
    constants::MOON_WORK,
    diagnostic::INVALID_MOON_MOD_CONFIG,
    manifest::{ManifestFieldError, ManifestFieldLabel},
    moon_pkg::{self, Declaration, Expr, Located},
    source::{SourceText, Span},
};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoonWork {
    #[serde(rename = "members", deserialize_with = "deserialize_use_paths")]
    pub use_paths: Vec<PathBuf>,
}

impl MoonWork {
    pub fn read(path: &Path) -> anyhow::Result<Self> {
        let (_, members) = WorkspaceSource::read(path)?;
        Ok(Self {
            use_paths: members.into_iter().map(|member| member.inner).collect(),
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct WorkspaceSource {
    pub(crate) path: PathBuf,
    text: Arc<SourceText>,
}

impl WorkspaceSource {
    pub(crate) fn read(path: &Path) -> anyhow::Result<(Self, Vec<Located<PathBuf>>)> {
        if path.file_name().and_then(|name| name.to_str()) != Some(MOON_WORK) {
            anyhow::bail!(
                "expected workspace file to be `{}`, got `{}`",
                MOON_WORK,
                path.display()
            );
        }

        let content = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read workspace file `{}`", path.display()))?;
        let source = Self {
            path: path.to_owned(),
            text: SourceText::shared(content),
        };
        let members = source
            .parse()
            .with_context(|| format!("failed to parse workspace file `{}`", path.display()))?;
        Ok((source, members))
    }

    pub(crate) fn error(
        &self,
        message: String,
        declarations: Vec<(ManifestFieldLabel, Span)>,
    ) -> ManifestFieldError {
        ManifestFieldError {
            error_code: INVALID_MOON_MOD_CONFIG,
            path: self.path.clone(),
            source_text: Some(Arc::clone(&self.text)),
            message,
            declarations,
        }
    }

    fn parse(&self) -> Result<Vec<Located<PathBuf>>, ManifestFieldError> {
        use ManifestFieldLabel::{Key, Syntax, Value};

        let input = self.text.as_str();
        let tokens = moon_pkg::tokenize(input, 0)
            .map_err(|err| self.error(err.kind.to_string(), vec![(Syntax, err.span)]))?;
        let declarations = moon_pkg::parse_tokens(input, tokens)
            .map_err(|err| self.error(err.to_string(), vec![(Syntax, err.span().clone())]))?;

        // Decode the single workspace field directly so each path keeps its own span.
        let mut members = None;
        for decl in declarations {
            let (key, value) = match decl.inner {
                Declaration::Assign { key, value } => (key, Some(value)),
                Declaration::Call { key, .. } => (key, None),
                Declaration::Import { keyword, .. } => {
                    (Located::new("import".into(), keyword), None)
                }
            };
            if key.inner != "members" {
                return Err(self.error(
                    format!("unknown field `{}`, expected `members`", key.inner),
                    vec![(Key(key.inner), key.span)],
                ));
            }
            if let Some((first, _)) = members.replace((key.span.clone(), value)) {
                return Err(self.error(
                    "duplicate field `members` in moon.work".into(),
                    vec![
                        (Key("members".into()), key.span),
                        (Key("members".into()), first),
                    ],
                ));
            }
        }

        let Some((key, value)) = members else {
            let eof = input.len();
            return Err(self.error(
                "missing field `members` in moon.work".into(),
                vec![(Syntax, Span { bytes: eof..eof })],
            ));
        };
        let Some(Located {
            inner: Expr::Array(paths),
            ..
        }) = value
        else {
            return Err(self.error(
                "`members` must be an array of paths".into(),
                vec![(Value("members".into()), value.map_or(key, |v| v.span))],
            ));
        };
        paths
            .into_iter()
            .map(|item| match item.inner {
                Expr::String(path) => Ok(Located::new(PathBuf::from(path), item.span)),
                _ => Err(self.error(
                    "workspace member must be a string".into(),
                    vec![(Value("members".into()), item.span)],
                )),
            })
            .collect()
    }
}

fn deserialize_use_paths<'de, D>(deserializer: D) -> Result<Vec<PathBuf>, D::Error>
where
    D: Deserializer<'de>,
{
    let use_paths = Vec::<String>::deserialize(deserializer)?;
    Ok(use_paths.into_iter().map(PathBuf::from).collect())
}

fn manifest_path_string(path: &Path) -> String {
    if path.is_absolute() {
        path.to_string_lossy().into_owned()
    } else {
        path.to_string_lossy().replace('\\', "/")
    }
}

pub fn workspace_manifest_path(dir: &Path) -> Option<PathBuf> {
    let dsl = dir.join(MOON_WORK);
    dsl.exists().then_some(dsl)
}

pub fn write_workspace(dir: &Path, work: &MoonWork) -> anyhow::Result<()> {
    let path = dir.join(MOON_WORK);
    let file = File::create(path)?;
    let mut writer = BufWriter::new(file);
    write_text_with_trailing_newline(&mut writer, &format_workspace_dsl(work)?)
}

pub fn canonical_workspace_module_dirs(
    workspace_root: &Path,
    work: &MoonWork,
) -> anyhow::Result<Vec<PathBuf>> {
    work.use_paths
        .iter()
        .map(|path| canonical_workspace_member(workspace_root, path))
        .collect::<anyhow::Result<BTreeSet<_>>>()
        .map(Vec::from_iter)
}

pub(crate) fn canonical_workspace_member(root: &Path, member: &Path) -> anyhow::Result<PathBuf> {
    let path = match dunce::canonicalize(root.join(member)) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            anyhow::bail!("workspace member `{}` does not exist", member.display());
        }
        result => result.with_context(|| {
            format!(
                "failed to resolve workspace member `{}` from `{}`",
                member.display(),
                root.display()
            )
        })?,
    };
    if !path.is_dir() {
        anyhow::bail!("workspace member `{}` is not a directory", member.display());
    }
    Ok(path)
}

pub fn format_workspace_dsl(work: &MoonWork) -> anyhow::Result<String> {
    let mut out = String::new();

    if work.use_paths.is_empty() {
        out.push_str("members = []\n");
    } else {
        out.push_str("members = [\n");
        for use_path in &work.use_paths {
            out.push_str("  ");
            out.push_str(&serde_json_lenient::to_string(&manifest_path_string(
                use_path,
            ))?);
            out.push_str(",\n");
        }
        out.push_str("]\n");
    }

    Ok(out)
}

fn write_text_with_trailing_newline(writer: &mut impl Write, content: &str) -> anyhow::Result<()> {
    writer.write_all(content.as_bytes())?;
    if !content.ends_with('\n') {
        writer.write_all(b"\n")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_workspace_dsl(content: &str) -> Result<Vec<Located<PathBuf>>, ManifestFieldError> {
        WorkspaceSource {
            path: MOON_WORK.into(),
            text: SourceText::shared(content),
        }
        .parse()
    }

    #[test]
    fn parse_workspace_dsl_rejects_conditional_imports() {
        assert!(
            parse_workspace_dsl(
                r#"members = []
#cfg(target = "native")
import { "example/dep@1.2.3" }
"#,
            )
            .is_err()
        );
    }

    #[test]
    fn parse_workspace_dsl_with_members() {
        let parsed = parse_workspace_dsl(
            r#"
                members = ["./app", "./shared"]
            "#,
        )
        .unwrap();

        assert_eq!(
            parsed
                .into_iter()
                .map(|member| member.inner)
                .collect::<Vec<_>>(),
            vec![PathBuf::from("./app"), PathBuf::from("./shared")]
        );
    }

    #[test]
    fn parse_workspace_dsl_with_empty_members() {
        let parsed = parse_workspace_dsl("members = []").unwrap();

        assert!(parsed.is_empty());
    }

    #[test]
    fn workspace_members_must_be_directories() {
        let workspace_root = tempfile::tempdir().unwrap();
        std::fs::write(workspace_root.path().join("member.mbt"), "").unwrap();
        let workspace = MoonWork {
            use_paths: vec![PathBuf::from("member.mbt")],
        };

        let error = canonical_workspace_module_dirs(workspace_root.path(), &workspace).unwrap_err();

        assert_eq!(
            error.to_string(),
            "workspace member `member.mbt` is not a directory"
        );
    }

    #[test]
    fn format_relative_workspace_paths_with_forward_slashes() {
        let workspace = MoonWork {
            use_paths: vec![PathBuf::from(".").join("app").join("main")],
        };

        let json = format_workspace_dsl(&workspace).unwrap();
        assert_eq!(json, "members = [\n  \"./app/main\",\n]\n");
    }

    #[cfg(windows)]
    #[test]
    fn format_absolute_workspace_paths_without_normalizing_separators() {
        let workspace = MoonWork {
            use_paths: vec![PathBuf::from(r"C:\repo\app")],
        };

        let json = format_workspace_dsl(&workspace).unwrap();
        assert_eq!(json, "members = [\n  \"C:\\\\repo\\\\app\",\n]\n");
    }

    #[cfg(not(windows))]
    #[test]
    fn format_absolute_workspace_paths_without_normalizing_separators() {
        let workspace = MoonWork {
            use_paths: vec![PathBuf::from("/repo/app")],
        };

        let json = format_workspace_dsl(&workspace).unwrap();
        assert_eq!(json, "members = [\n  \"/repo/app\",\n]\n");
    }

    #[test]
    fn write_text_with_trailing_newline_appends_missing_newline() {
        let mut out = Vec::new();
        write_text_with_trailing_newline(&mut out, "members = []").unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "members = []\n");
    }

    #[test]
    fn workspace_manifest_path_returns_none_without_workspace_file() {
        let dir =
            std::env::temp_dir().join(format!("moonutil-workspace-test-{}", std::process::id()));

        assert_eq!(workspace_manifest_path(&dir), None);
    }
}
