use crate::{app_state::AppState, error::AppError};
use serde::{Deserialize, Serialize};
use tauri::State;

// The asset usage read command exposes the stable wire contract while the
// application service owns all repository queries. It is strictly read-only.

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetUsageItemView {
    pub entity_type: String,
    pub entity_id: String,
    pub display_name: String,
    pub relation_type: String,
    pub scope_type: Option<String>,
    pub scope_id: Option<String>,
    pub shot_id: Option<String>,
    pub profile_type: Option<String>,
    pub reference_set_id: Option<String>,
    pub blocking: bool,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetUsageSummaryView {
    pub asset_id: String,
    pub total: usize,
    pub blocking_count: usize,
    pub reference_sets: Vec<AssetUsageItemView>,
    pub profiles: Vec<AssetUsageItemView>,
    pub shots: Vec<AssetUsageItemView>,
    pub legacy_references: Vec<AssetUsageItemView>,
    pub production_history: Vec<AssetUsageItemView>,
    pub items: Vec<AssetUsageItemView>,
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_usage_get(
    state: State<'_, AppState>,
    project_id: String,
    asset_id: String,
) -> Result<AssetUsageSummaryView, AppError> {
    super::validate_project_id(&project_id)?;
    let usage = state
        .assets
        .usage
        .asset_usage(&project_id, &asset_id)
        .await
        .map_err(map_usage_error)?;
    into_wire_usage(usage)
}

fn map_usage_error<E: std::fmt::Display>(error: E) -> AppError {
    let message = error.to_string();
    if message.contains("NOT_FOUND") {
        AppError::database(message)
    } else if message.contains("REPOSITORY") || message.contains("database") {
        AppError::database(message)
    } else {
        AppError::invalid_input(message)
    }
}

fn into_wire_usage<T: Serialize>(usage: T) -> Result<AssetUsageSummaryView, AppError> {
    serde_json::from_value(serde_json::to_value(usage).map_err(|error| {
        AppError::internal(format!(
            "asset usage response serialization failed: {error}"
        ))
    })?)
    .map_err(|error| AppError::internal(format!("asset usage response shape invalid: {error}")))
}
