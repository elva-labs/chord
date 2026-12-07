//! A harness's models, read on the project's machine.

use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::HashMap, path::Path};

/// A model a harness always takes, in menu order. Lower tiers are more capable.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelEntry {
    pub id: Cow<'static, str>,
    pub label: Cow<'static, str>,
    pub tier: Option<u8>,
}

/// The models a harness offers, in the order it lists them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelCatalog {
    pub models: Vec<crate::integrated::ModelInfo>,
}

pub struct ModelsCtx<'a> {
    pub env: &'a HashMap<String, String>,
    pub home: Option<&'a Path>,
    pub config_dir: Option<&'a str>,
    pub project: &'a Path,
}

pub trait Models: Send + Sync {
    fn read(&self, ctx: &ModelsCtx<'_>) -> Result<ModelCatalog, String>;
}

/// The preset model on the first harness whose turns Chord hears.
pub(crate) fn preset(registry: &crate::adapter::Registry, tier: u8) -> (String, String) {
    let description = registry
        .adapters()
        .find(|harness| harness.caps().heard)
        .map(|harness| harness.describe());
    let model = description.and_then(|description| {
        description
            .models
            .iter()
            .find(|model| model.tier == Some(tier))
            .or_else(|| description.models.first())
    });
    (
        description
            .map(|description| description.id.to_string())
            .unwrap_or_default(),
        model
            .map(|model| model.id.to_string())
            .unwrap_or_else(|| crate::workflow::HARNESS_DEFAULT.into()),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn model_entries_deserialize_owned_manifest_values() {
        let entry: super::ModelEntry = serde_json::from_value(serde_json::json!({
            "id": "model", "label": "Model", "tier": 2
        }))
        .unwrap();
        assert_eq!(entry.id, "model");
        assert_eq!(entry.label, "Model");
        assert_eq!(entry.tier, Some(2));
    }
}
