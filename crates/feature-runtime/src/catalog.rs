// Modified for standalone MCP packaging; original MIT attribution: LICENSES/ORIGIN-MIT.txt.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Feature {
    pub id: String,
    pub name: String,
    pub group: String,
    pub description: String,
    pub example: String,
    pub dependencies: Vec<String>,
    pub supported: bool,
    #[serde(default)]
    pub platforms: Vec<String>,
    #[serde(default)]
    pub availability: String,
    #[serde(default)]
    pub capability: String,
    #[serde(default)]
    pub optional_integrations: Vec<String>,
    #[serde(default)]
    pub module_id: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub id: String,
    pub name: String,
    pub depends_on: Vec<String>,
    pub conflicts: Vec<String>,
    pub platforms: Vec<String>,
    pub guidance: String,
    pub size_bytes: Option<u64>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Catalog {
    pub schema_version: u8,
    pub features: Vec<Feature>,
    pub dependencies: Vec<Dependency>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub schema_version: u8,
    pub revision: u64,
    pub preset: String,
    pub desktop_ui: bool,
    pub features: BTreeSet<String>,
    pub skipped_dependencies: BTreeSet<String>,
}
impl Default for Selection {
    fn default() -> Self {
        Self {
            schema_version: 1,
            revision: 0,
            preset: "custom".into(),
            desktop_ui: true,
            features: BTreeSet::new(),
            skipped_dependencies: BTreeSet::new(),
        }
    }
}
#[derive(Debug, Serialize)]
pub struct PlanItem {
    pub id: String,
    pub name: String,
    pub action: String,
    pub required_by: Vec<String>,
    pub reason: String,
    pub guidance: String,
    pub size_bytes: Option<u64>,
    pub observation: Option<crate::inventory::Observation>,
}
#[derive(Debug, Serialize)]
pub struct Plan {
    pub dependencies: Vec<PlanItem>,
    pub blocked_features: BTreeMap<String, Vec<String>>,
}
impl Catalog {
    pub fn bundled() -> Self {
        let mut catalog: Self =
            serde_json::from_str(include_str!("../../../configs/setup/features.json"))
                .expect("compiled feature catalog");
        let modules: serde_json::Value = serde_json::from_str(include_str!(
            "../../../configs/local/module-install-catalog.json"
        ))
        .expect("compiled module catalog");
        let platforms = vec!["macos".into(), "windows".into(), "linux".into()];
        for feature in &mut catalog.features {
            feature.platforms = platforms.clone();
            feature.availability = if feature.supported {
                "local; external service and native acceptance remain separate"
            } else {
                "Unavailable in this local setup; separate opt-in and acceptance required"
            }
            .into();
            feature.capability = if feature.supported {
                "mcp-only"
            } else {
                "not-exposed"
            }
            .into();
            if feature.id == "comfy-create" {
                feature.optional_integrations = vec![
                    "Approved models and input images must already be installed separately".into(),
                ];
            }
        }
        // Setup coverage follows the existing module recipes, independently of MCP exposure.
        for (id, name) in [
            ("python", "Python 3.12"),
            ("ffmpeg", "FFmpeg"),
            ("capture", "Capture devices"),
            ("docker", "Docker Desktop"),
            ("blender", "Blender"),
            ("krita", "Krita"),
        ] {
            catalog.dependencies.push(Dependency { id:id.into(), name:name.into(), depends_on:vec![], conflicts:vec![], platforms:platforms.clone(), guidance:"Set up external prerequisites separately using their official instructions. This package includes no installers, models or service startup. Dependency observation is not operational acceptance.".into(), size_bytes:None });
        }
        for (id, module) in modules["modules"].as_object().expect("module catalog") {
            let group = match id.as_str() {
                "sports-analytics"
                | "content-creation"
                | "image-editing"
                | "nature-generation"
                | "cityscape-generation"
                | "marketing-crosswalk" => "creator",
                "backend-api" | "broadcast-graphics" | "observability" | "infrastructure"
                | "audio-production" | "character-avatar" | "ai-agents" => "stream",
                _ => "shared",
            };
            let feature_id = format!("module:{id}");
            let mut deps: Vec<String> = module["depends_on"]
                .as_array()
                .unwrap()
                .iter()
                .map(|d| format!("module:{}", d.as_str().unwrap()))
                .collect();
            if module["requirements"]
                .as_array()
                .is_some_and(|r| !r.is_empty())
            {
                deps.push("python".into());
            }
            if module["compose_services"]
                .as_array()
                .is_some_and(|r| !r.is_empty())
                || id == "infrastructure"
            {
                deps.push("docker".into());
            }
            match id.as_str() {
                "creator-experience" => {
                    deps.extend(["obs".into(), "capture".into(), "ffmpeg".into()])
                }
                "soundboard" => deps.push("obs".into()),
                "content-creation" => deps.extend(["blender".into(), "ffmpeg".into()]),
                "image-editing" => deps.extend(["krita".into(), "comfyui".into()]),
                _ => {}
            }
            catalog.dependencies.push(Dependency {
                id: feature_id.clone(),
                name: id.clone(),
                depends_on: deps,
                conflicts: vec![],
                platforms: platforms.clone(),
                guidance: module["remaining"]
                    .as_str()
                    .unwrap_or("Manual acceptance required")
                    .into(),
                size_bytes: None,
            });
            catalog.features.push(Feature { id:feature_id.clone(), name:id.replace('-', " "), group:group.into(), description:module["remaining"].as_str().unwrap_or("Manual setup").into(), example:format!("Observe declared prerequisites for externally managed {id}."), dependencies:vec![feature_id], supported:true, platforms:platforms.clone(), availability:"External setup metadata only; applications and native acceptance are separate".into(), capability:"external-prerequisite metadata; no installer or execution tool".into(), optional_integrations:vec!["Accounts, cloud, licensed models and experimental extensions need separate opt-in".into()], module_id:Some(id.clone()) });
        }
        catalog
    }
    pub fn preset(&self, preset: &str, desktop_ui: bool) -> Result<Selection> {
        if !matches!(preset, "full" | "creator" | "stream") {
            return Err(Error::invalid());
        }
        Ok(Selection {
            preset: preset.into(),
            desktop_ui,
            features: self
                .features
                .iter()
                .filter(|f| {
                    f.supported
                        && (f.platforms.is_empty()
                            || f.platforms.iter().any(|p| p == std::env::consts::OS))
                        && (preset == "full" || f.group == preset || f.group == "shared")
                })
                .map(|f| f.id.clone())
                .collect(),
            ..Selection::default()
        })
    }
    pub fn plan(
        &self,
        selection: &Selection,
        platform: &str,
        available: &BTreeSet<String>,
    ) -> Result<Plan> {
        if selection.schema_version != 1
            || !matches!(
                selection.preset.as_str(),
                "custom" | "full" | "creator" | "stream"
            )
        {
            return Err(Error::invalid());
        }
        let deps: BTreeMap<_, _> = self
            .dependencies
            .iter()
            .map(|d| (d.id.as_str(), d))
            .collect();
        if deps.len() != self.dependencies.len()
            || selection
                .skipped_dependencies
                .iter()
                .any(|d| !deps.contains_key(d.as_str()))
        {
            return Err(Error::invalid());
        }
        fn visit(
            id: &str,
            deps: &BTreeMap<&str, &Dependency>,
            visiting: &mut BTreeSet<String>,
            out: &mut Vec<String>,
        ) -> Result<()> {
            if visiting.contains(id) {
                return Err(Error::new("dependency_cycle", "Catalog dependency cycle"));
            }
            if out.iter().any(|v| v == id) {
                return Ok(());
            }
            let dep = deps.get(id).ok_or_else(Error::invalid)?;
            visiting.insert(id.into());
            for child in &dep.depends_on {
                visit(child, deps, visiting, out)?;
            }
            visiting.remove(id);
            out.push(id.into());
            Ok(())
        }
        let mut order = Vec::new();
        let mut required: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for id in &selection.features {
            let feature = self
                .features
                .iter()
                .find(|f| &f.id == id && f.supported)
                .ok_or_else(Error::invalid)?;
            if !feature.platforms.is_empty() && !feature.platforms.iter().any(|p| p == platform) {
                return Err(Error::new(
                    "unsupported_platform",
                    "Selected feature is unavailable on this platform",
                ));
            }
            let mut closure = Vec::new();
            for dependency in &feature.dependencies {
                visit(dependency, &deps, &mut BTreeSet::new(), &mut closure)?;
            }
            for dependency in closure {
                let dep = deps[dependency.as_str()];
                if !dep.platforms.iter().any(|p| p == platform) {
                    return Err(Error::new(
                        "unsupported_platform",
                        "Selected feature is unavailable on this platform",
                    ));
                }
                required
                    .entry(dependency.clone())
                    .or_default()
                    .insert(id.clone());
                if !order.contains(&dependency) {
                    order.push(dependency);
                }
            }
        }
        let mut blocked = BTreeMap::<String, Vec<String>>::new();
        let mut items = Vec::new();
        for id in &order {
            let dep = deps[id.as_str()];
            if dep
                .conflicts
                .iter()
                .any(|other| required.contains_key(other))
            {
                return Err(Error::new(
                    "dependency_conflict",
                    "Selected dependencies conflict",
                ));
            }
            // Skipping an installed dependency is deliberate: never silently bypass it.
            let mut closure = Vec::new();
            visit(id, &deps, &mut BTreeSet::new(), &mut closure)?;
            let skipped: Vec<_> = closure
                .iter()
                .filter(|d| selection.skipped_dependencies.contains(*d))
                .cloned()
                .collect();
            for feature in &required[id] {
                if !skipped.is_empty() {
                    blocked
                        .entry(feature.clone())
                        .or_default()
                        .extend(skipped.clone());
                }
            }
            let action = if !skipped.is_empty() {
                "skip"
            } else if available.contains(id) {
                "reuse-existing"
            } else {
                "install"
            };
            items.push(PlanItem {
                id: id.clone(),
                name: dep.name.clone(),
                action: action.into(),
                required_by: required[id].iter().cloned().collect(),
                reason: format!(
                    "Required by {} selected feature(s); {}",
                    required[id].len(),
                    if skipped.is_empty() {
                        "install only after explicit local consent"
                    } else {
                        "a required dependency was skipped"
                    }
                ),
                guidance: dep.guidance.clone(),
                size_bytes: dep.size_bytes,
                observation: None,
            });
        }
        for ids in blocked.values_mut() {
            ids.sort();
            ids.dedup();
        }
        Ok(Plan {
            dependencies: items,
            blocked_features: blocked,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_local_setup_covers_every_existing_recipe_with_product_platform_and_manual_boundaries() {
        let c = Catalog::bundled();
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../configs/local/module-install-catalog.json"
        ))
        .unwrap();
        let full = c.preset("full", true).unwrap();
        let creator = c.preset("creator", false).unwrap();
        let stream = c.preset("stream", false).unwrap();
        for id in source["modules"].as_object().unwrap().keys() {
            let feature = c
                .features
                .iter()
                .find(|f| f.module_id.as_deref() == Some(id))
                .unwrap();
            assert!(full.features.contains(&feature.id));
            assert!(!feature.platforms.is_empty());
            assert!(!feature.availability.is_empty());
            assert_eq!(
                creator.features.contains(&feature.id),
                matches!(feature.group.as_str(), "creator" | "shared")
            );
            assert_eq!(
                stream.features.contains(&feature.id),
                matches!(feature.group.as_str(), "stream" | "shared")
            );
            assert_eq!(
                feature.capability,
                "external-prerequisite metadata; no installer or execution tool"
            );
            assert!(!feature.optional_integrations.is_empty());
        }
        let p = c.plan(&full, "macos", &BTreeSet::new()).unwrap();
        for id in ["blender", "krita", "python", "docker", "ffmpeg", "capture"] {
            assert!(p.dependencies.iter().any(|d| d.id == id));
        }
        let minimal = Selection {
            features: BTreeSet::from(["workflow-discovery".into()]),
            ..Selection::default()
        };
        assert!(c
            .plan(&minimal, "macos", &BTreeSet::new())
            .unwrap()
            .dependencies
            .is_empty());
    }
    #[test]
    fn presets_are_deterministic_and_do_not_enable_excluded_features() {
        let c = Catalog::bundled();
        let full = c.preset("full", false).unwrap();
        assert!(!full.desktop_ui);
        assert!(full.features.contains("comfy-create"));
        assert!(!full.features.contains("cloud"));
        assert!(!full.features.contains("broadcast"));
        let creator = c.preset("creator", true).unwrap();
        assert!(!creator.features.contains("obs-read"));
        assert_eq!(
            c.plan(&full, "macos", &BTreeSet::new())
                .unwrap()
                .dependencies
                .iter()
                .filter(|d| ["local-network", "comfyui", "obs"].contains(&d.id.as_str()))
                .map(|d| d.id.as_str())
                .collect::<Vec<_>>(),
            vec!["local-network", "comfyui", "obs"]
        );
    }
    #[test]
    fn shared_dependencies_explain_all_users_and_reuse_is_observed() {
        let c = Catalog::bundled();
        let s = c.preset("full", true).unwrap();
        let p = c
            .plan(&s, "macos", &BTreeSet::from(["obs".into()]))
            .unwrap();
        assert_eq!(
            p.dependencies[0].required_by,
            vec![
                "comfy-create",
                "module:creator-experience",
                "module:image-editing",
                "module:soundboard",
                "obs-read"
            ]
        );
        assert_eq!(
            p.dependencies
                .iter()
                .find(|d| d.id == "obs")
                .unwrap()
                .action,
            "reuse-existing"
        );
    }
    #[test]
    fn skipped_shared_dependency_blocks_every_dependent_feature() {
        let c = Catalog::bundled();
        let mut s = c.preset("full", true).unwrap();
        s.skipped_dependencies.insert("local-network".into());
        let p = c
            .plan(&s, "macos", &BTreeSet::from(["obs".into()]))
            .unwrap();
        assert_eq!(
            p.blocked_features
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            vec![
                "comfy-create",
                "module:creator-experience",
                "module:image-editing",
                "module:soundboard",
                "obs-read"
            ]
        );
        for id in ["local-network", "comfyui", "obs"] {
            assert_eq!(
                p.dependencies.iter().find(|d| d.id == id).unwrap().action,
                "skip"
            );
        }
        assert_eq!(
            p.dependencies
                .iter()
                .find(|d| d.id == "python")
                .unwrap()
                .action,
            "install"
        );
    }
    #[test]
    fn unknown_unsupported_versions_platforms_cycles_and_conflicts_fail_closed() {
        let mut c = Catalog::bundled();
        let mut s = c.preset("full", true).unwrap();
        s.features.insert("shell".into());
        assert!(c.plan(&s, "macos", &BTreeSet::new()).is_err());
        s.features.remove("shell");
        s.features.insert("cloud".into());
        assert!(c.plan(&s, "macos", &BTreeSet::new()).is_err());
        s.features.remove("cloud");
        s.schema_version = 2;
        assert!(c.plan(&s, "macos", &BTreeSet::new()).is_err());
        s.schema_version = 1;
        assert!(c.plan(&s, "unsupported", &BTreeSet::new()).is_err());
        c.dependencies[0].depends_on.push("obs".into());
        assert_eq!(
            c.plan(&s, "macos", &BTreeSet::new()).unwrap_err().code,
            "dependency_cycle"
        );
        c.dependencies[0].depends_on.clear();
        c.dependencies[1].conflicts.push("obs".into());
        assert_eq!(
            c.plan(&s, "macos", &BTreeSet::new()).unwrap_err().code,
            "dependency_conflict"
        );
    }
    #[test]
    fn empty_selection_needs_no_dependency_and_unknown_skips_are_rejected() {
        let c = Catalog::bundled();
        let mut s = Selection::default();
        assert!(c
            .plan(&s, "anything", &BTreeSet::new())
            .unwrap()
            .dependencies
            .is_empty());
        s.skipped_dependencies.insert("arbitrary".into());
        assert!(c.plan(&s, "macos", &BTreeSet::new()).is_err());
    }
}
