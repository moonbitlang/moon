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

//! Cargo-style feature selection for MoonBit modules.
//!
//! Features and optional dependencies are declared in `moon.mod`. A feature can
//! enable other features by name and optional dependencies with `dep:<name>`.
//! Optional dependencies that are not referenced with `dep:` also expose an
//! implicit feature with the same name, matching Cargo's behavior.

use std::collections::VecDeque;

use indexmap::{IndexMap, IndexSet};
use thiserror::Error;

use crate::dependency::SourceDependencyInfo;

/// Feature flags passed from the command line for root modules.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeatureSelection {
    /// Explicitly requested feature names.
    pub features: Vec<String>,
    /// Enable every feature declared by the selected root modules.
    pub all_features: bool,
    /// Do not enable the `default` feature automatically.
    pub no_default_features: bool,
}

impl FeatureSelection {
    pub fn is_empty(&self) -> bool {
        self.features.is_empty() && !self.all_features && !self.no_default_features
    }
}

/// The resolved feature state of one module.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModuleFeatures {
    /// Enabled feature names, including `default` when it was enabled.
    pub enabled: IndexSet<String>,
    /// Optional dependencies activated by the enabled features.
    pub optional_deps: IndexSet<String>,
    /// Declared optional dependencies that are not active.
    pub disabled_optional_deps: IndexSet<String>,
}

impl ModuleFeatures {
    pub fn is_feature_enabled(&self, name: &str) -> bool {
        self.enabled.contains(name)
    }

    pub fn is_optional_dep_enabled(&self, name: &str) -> bool {
        self.optional_deps.contains(name)
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum FeatureError {
    #[error("invalid feature name `{0}` in `features`")]
    InvalidName(String),
    #[error("feature `{feature}` references unknown feature `{reference}`")]
    UnknownFeature { feature: String, reference: String },
    #[error(
        "feature `{feature}` references `dep:{dependency}`, but `{dependency}` is not an optional dependency"
    )]
    NotOptionalDependency { feature: String, dependency: String },
    #[error("unknown feature `{feature}`; available features: {available}")]
    UnknownRequested { feature: String, available: String },
}

fn is_optional_dep(deps: &IndexMap<String, SourceDependencyInfo>, name: &str) -> bool {
    deps.get(name)
        .is_some_and(SourceDependencyInfo::is_optional)
}

/// Optional dependency names referenced through `dep:<name>` by any feature.
fn explicit_dep_references(features: &IndexMap<String, Vec<String>>) -> IndexSet<String> {
    features
        .values()
        .flatten()
        .filter_map(|item| item.strip_prefix("dep:"))
        .map(str::to_owned)
        .collect()
}

/// Feature names available on a module, including Cargo-style implicit features
/// created for optional dependencies that are not referenced with `dep:`.
pub fn available_features(
    features: &IndexMap<String, Vec<String>>,
    deps: &IndexMap<String, SourceDependencyInfo>,
) -> IndexSet<String> {
    let referenced = explicit_dep_references(features);
    let mut available: IndexSet<String> = features.keys().cloned().collect();
    for (name, dep) in deps {
        if dep.is_optional() && !referenced.contains(name) && !features.contains_key(name) {
            available.insert(name.clone());
        }
    }
    available
}

fn implicit_optional_features(
    features: &IndexMap<String, Vec<String>>,
    deps: &IndexMap<String, SourceDependencyInfo>,
) -> IndexSet<String> {
    let referenced = explicit_dep_references(features);
    deps.iter()
        .filter(|(name, dep)| {
            dep.is_optional() && !referenced.contains(*name) && !features.contains_key(*name)
        })
        .map(|(name, _)| name.clone())
        .collect()
}

/// Validate feature declarations against the module's dependencies.
pub fn validate_features(
    features: &IndexMap<String, Vec<String>>,
    deps: &IndexMap<String, SourceDependencyInfo>,
) -> Result<(), FeatureError> {
    for (name, items) in features {
        if name.is_empty() || name.starts_with("dep:") {
            return Err(FeatureError::InvalidName(name.clone()));
        }
        for item in items {
            if let Some(dependency) = item.strip_prefix("dep:")
                && !is_optional_dep(deps, dependency)
            {
                return Err(FeatureError::NotOptionalDependency {
                    feature: name.clone(),
                    dependency: dependency.to_owned(),
                });
            }
        }
    }

    let implicit = implicit_optional_features(features, deps);
    for (name, items) in features {
        for item in items {
            if item.starts_with("dep:") {
                continue;
            }
            if item.is_empty() || (!features.contains_key(item) && !implicit.contains(item)) {
                return Err(FeatureError::UnknownFeature {
                    feature: name.clone(),
                    reference: item.clone(),
                });
            }
        }
    }
    Ok(())
}

/// Resolve the features and optional dependencies active for one module.
pub fn resolve_features(
    features: &IndexMap<String, Vec<String>>,
    deps: &IndexMap<String, SourceDependencyInfo>,
    selection: &FeatureSelection,
) -> Result<ModuleFeatures, FeatureError> {
    validate_features(features, deps)?;
    let implicit = implicit_optional_features(features, deps);
    let available = available_features(features, deps);

    let mut pending = VecDeque::new();
    if selection.all_features {
        for name in &available {
            pending.push_back(name.clone());
        }
    } else {
        if !selection.no_default_features && features.contains_key("default") {
            pending.push_back("default".to_owned());
        }
        for name in &selection.features {
            if !available.contains(name) {
                return Err(FeatureError::UnknownRequested {
                    feature: name.clone(),
                    available: available.iter().cloned().collect::<Vec<_>>().join(", "),
                });
            }
            pending.push_back(name.clone());
        }
    }

    let mut resolved = ModuleFeatures::default();
    while let Some(name) = pending.pop_front() {
        if resolved.enabled.contains(&name) {
            continue;
        }
        resolved.enabled.insert(name.clone());
        if let Some(items) = features.get(&name) {
            for item in items {
                if let Some(dependency) = item.strip_prefix("dep:") {
                    resolved.optional_deps.insert(dependency.to_owned());
                } else {
                    pending.push_back(item.clone());
                }
            }
        } else if implicit.contains(&name) {
            resolved.optional_deps.insert(name);
        }
    }

    for (name, dep) in deps {
        if dep.is_optional() && !resolved.optional_deps.contains(name) {
            resolved.disabled_optional_deps.insert(name.clone());
        }
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dependency::{SourceDependencyInfo, SourceRegistryDependencyInfo};

    fn optional(version: &str) -> SourceDependencyInfo {
        SourceDependencyInfo::Registry(SourceRegistryDependencyInfo {
            version: Some(version.parse().unwrap()),
            optional: true,
        })
    }

    fn required(version: &str) -> SourceDependencyInfo {
        SourceDependencyInfo::Simple(version.parse().unwrap())
    }

    fn features(entries: &[(&str, &[&str])]) -> IndexMap<String, Vec<String>> {
        entries
            .iter()
            .map(|(name, items)| {
                (
                    (*name).to_owned(),
                    items.iter().map(|item| (*item).to_owned()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn resolves_default_and_explicit_optional_dependencies() {
        let deps = IndexMap::from([
            ("alice/json".to_owned(), optional("1.0.0")),
            ("alice/http".to_owned(), optional("1.0.0")),
            ("alice/core".to_owned(), required("1.0.0")),
        ]);
        let features = features(&[
            ("default", &["json"]),
            ("json", &["dep:alice/json"]),
            ("http", &["dep:alice/http"]),
        ]);

        let default = resolve_features(&features, &deps, &FeatureSelection::default()).unwrap();
        assert!(default.is_feature_enabled("default"));
        assert!(default.is_feature_enabled("json"));
        assert!(default.is_optional_dep_enabled("alice/json"));
        assert!(!default.is_optional_dep_enabled("alice/http"));
        assert!(default.disabled_optional_deps.contains("alice/http"));

        let selection = FeatureSelection {
            features: vec!["http".into()],
            ..Default::default()
        };
        let resolved = resolve_features(&features, &deps, &selection).unwrap();
        assert!(resolved.is_feature_enabled("json"));
        assert!(resolved.is_feature_enabled("http"));
        assert!(resolved.is_optional_dep_enabled("alice/http"));

        let minimal = resolve_features(
            &features,
            &deps,
            &FeatureSelection {
                no_default_features: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!minimal.is_feature_enabled("default"));
        assert!(minimal.optional_deps.is_empty());
    }

    #[test]
    fn optional_dependency_implicitly_creates_a_feature() {
        let deps = IndexMap::from([("alice/json".to_owned(), optional("1.0.0"))]);
        let features = IndexMap::new();
        let resolved = resolve_features(
            &features,
            &deps,
            &FeatureSelection {
                features: vec!["alice/json".into()],
                no_default_features: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(resolved.is_optional_dep_enabled("alice/json"));
    }

    #[test]
    fn rejects_invalid_feature_references() {
        let deps = IndexMap::from([("alice/core".to_owned(), required("1.0.0"))]);
        let bad_dep = features(&[("bad", &["dep:alice/core"])]);
        assert!(matches!(
            validate_features(&bad_dep, &deps),
            Err(FeatureError::NotOptionalDependency { .. })
        ));
        let bad = features(&[("bad", &["missing"])]);
        assert!(matches!(
            validate_features(&bad, &deps),
            Err(FeatureError::UnknownFeature { .. })
        ));
    }
}
