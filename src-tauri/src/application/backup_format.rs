use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub(crate) fn remap_snapshot_asset_references(
    value: &mut Value,
    asset_ids: &HashMap<String, String>,
) {
    match value {
        Value::Array(values) => {
            for value in values {
                remap_snapshot_asset_references(value, asset_ids);
            }
        }
        Value::Object(values) => {
            for value in values.values_mut() {
                remap_snapshot_asset_references(value, asset_ids);
            }
        }
        Value::String(value) => {
            if let Some(remapped) = asset_ids.get(value) {
                *value = remapped.clone();
            }
        }
        Value::Bool(_) | Value::Number(_) | Value::Null => {}
    }
}

pub(crate) fn collect_exact_asset_id_references(
    value: &Value,
    known_asset_ids: &HashSet<String>,
) -> Vec<String> {
    match value {
        Value::Array(values) => values
            .iter()
            .flat_map(|value| collect_exact_asset_id_references(value, known_asset_ids))
            .collect(),
        Value::Object(values) => values
            .values()
            .flat_map(|value| collect_exact_asset_id_references(value, known_asset_ids))
            .collect(),
        Value::String(value) if known_asset_ids.contains(value) => vec![value.clone()],
        Value::Bool(_) | Value::Number(_) | Value::Null | Value::String(_) => Vec::new(),
    }
}

pub(crate) fn validate_production_preparation_snapshot_json(
    snapshot_json: &str,
) -> Result<(), String> {
    let snapshot = serde_json::from_str::<ProductionPreparationSnapshotV1>(snapshot_json)
        .map_err(|error| format!("Production Preparation Snapshot JSON 无效：{error}"))?;
    if snapshot.schema_version != 1
        || snapshot.project_id.trim().is_empty()
        || snapshot.shot_id.trim().is_empty()
        || !matches!(snapshot.stage.as_str(), "image" | "video")
        || snapshot.context_hash.trim().is_empty()
        || snapshot.resolved_at.trim().is_empty()
        || snapshot.prepared_at.trim().is_empty()
        || !snapshot.reference_assets.is_array()
    {
        return Err(String::from("Production Preparation Snapshot V1 字段无效"));
    }

    let _ = (
        &snapshot.structure,
        &snapshot.profiles,
        &snapshot.reference_sets,
        &snapshot.prompt,
        &snapshot.workflow,
        &snapshot.output_spec,
        &snapshot.stage_input,
        &snapshot.frozen_generation_values,
        &snapshot.readiness,
        &snapshot.comfy_capability_evidence,
    );
    for reference in snapshot
        .reference_assets
        .as_array()
        .expect("reference_assets was checked to be an array")
    {
        let Some(reference) = reference.as_object() else {
            return Err(String::from(
                "Production Preparation Snapshot referenceAssets 必须是对象数组",
            ));
        };
        let valid_string = |key: &str| {
            reference
                .get(key)
                .and_then(Value::as_str)
                .is_some_and(|value| !value.trim().is_empty())
        };
        let valid_ordinal = reference
            .get("ordinal")
            .and_then(Value::as_i64)
            .is_some_and(|ordinal| ordinal >= 0);
        if !valid_string("assetId")
            || !valid_string("sha256")
            || !valid_string("role")
            || !valid_ordinal
        {
            return Err(String::from(
                "Production Preparation Snapshot referenceAsset 字段无效",
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProductionPreparationSnapshotV1 {
    pub(crate) schema_version: u32,
    pub(crate) project_id: String,
    pub(crate) shot_id: String,
    pub(crate) stage: String,
    pub(crate) context_hash: String,
    pub(crate) resolved_at: String,
    pub(crate) prepared_at: String,
    pub(crate) structure: Value,
    pub(crate) profiles: Value,
    pub(crate) reference_sets: Value,
    pub(crate) reference_assets: Value,
    pub(crate) prompt: Value,
    pub(crate) workflow: Value,
    pub(crate) output_spec: Value,
    pub(crate) stage_input: Value,
    pub(crate) frozen_generation_values: Value,
    pub(crate) readiness: Value,
    pub(crate) comfy_capability_evidence: Value,
}
