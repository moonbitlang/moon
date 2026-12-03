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

//! Conditional import checks and backend selection for the manifest DSL.
use super::{CfgAttribute, CfgExpr, CfgOp, Located, ParseError};
use crate::target::TargetBackend;

pub(super) const IMPORT_ONLY: &str = "`#cfg` can only be used before an import block";

impl std::str::FromStr for CfgOp {
    type Err = String;

    fn from_str(op: &str) -> Result<Self, Self::Err> {
        match op {
            "all" => Ok(Self::All),
            "any" => Ok(Self::Any),
            "not" => Ok(Self::Not),
            other => Err(format!(
                "unsupported `#cfg` condition `{other}`; expected `target = \"...\"`, \
                 `all(...)`, `any(...)`, `not(...)`, `true`, or `false`"
            )),
        }
    }
}

pub(super) fn import_targets(
    conditions: Vec<Located<CfgAttribute>>,
) -> Result<Option<Vec<TargetBackend>>, ParseError> {
    let mut allowed = None;
    for attr in conditions {
        let condition = targets(attr.inner.condition)?;
        allowed
            .get_or_insert_with(|| TargetBackend::all().to_vec())
            .retain(|backend| condition.contains(backend));
    }
    Ok(allowed)
}

fn targets(condition: Located<CfgExpr>) -> Result<Vec<TargetBackend>, ParseError> {
    let all = TargetBackend::all();
    match condition.inner {
        CfgExpr::Bool(true) => Ok(all.to_vec()),
        CfgExpr::Bool(false) => Ok(Vec::new()),
        CfgExpr::Target(name) => {
            let target = TargetBackend::str_to_backend(&name.inner).map_err(|err| {
                ParseError::InvalidCfg {
                    message: err.to_string(),
                    loc: name.span.loc,
                }
            })?;
            // Expand native to LLVM before combining boolean conditions, just as for source files.
            Ok(all
                .iter()
                .copied()
                .filter(|backend| backend.matches_file_target(target))
                .collect())
        }
        CfgExpr::Call { op, args } => {
            let args = args
                .into_iter()
                .map(targets)
                .collect::<Result<Vec<_>, _>>()?;
            if op.inner == CfgOp::Not && args.len() != 1 {
                return Err(ParseError::InvalidCfg {
                    message: "`not` requires exactly one cfg expression".into(),
                    loc: op.span.loc,
                });
            }
            Ok(all
                .iter()
                .copied()
                .filter(|backend| match op.inner {
                    CfgOp::All => args.iter().all(|set| set.contains(backend)),
                    CfgOp::Any => args.iter().any(|set| set.contains(backend)),
                    CfgOp::Not => !args[0].contains(backend),
                })
                .collect())
        }
    }
}
