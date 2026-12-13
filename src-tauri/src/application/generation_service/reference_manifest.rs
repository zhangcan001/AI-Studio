//! Validate frozen reference slots before any dispatch.
use super::*;

pub(crate) fn validate_reference_manifest(
    values: &BTreeMap<String, GenerationInputValue>,
    manifest: Option<&ReferenceManifest>,
) -> Result<(), GenerationInputPrepareError> {
    let Some(manifest) = manifest else {
        return Ok(());
    };
    let actual_asset_ids = match values.get(&manifest.input_key) {
        Some(GenerationInputValue::ImageAsset(asset_id)) => vec![asset_id.as_str().to_owned()],
        Some(GenerationInputValue::ImageAssets(asset_ids)) => asset_ids
            .iter()
            .map(|asset_id| asset_id.as_str().to_owned())
            .collect(),
        _ => Vec::new(),
    };
    let expected_asset_ids = manifest
        .asset_ids
        .iter()
        .map(|asset_id| asset_id.as_str().to_owned())
        .collect::<Vec<_>>();
    if actual_asset_ids != expected_asset_ids {
        return Err(GenerationInputPrepareError::ReferenceMappingIncomplete {
            input_key: manifest.input_key.clone(),
            expected_asset_ids,
            actual_asset_ids,
        });
    }
    Ok(())
}
