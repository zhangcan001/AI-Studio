use super::{
    error::ProductError,
    selection_ref::{ExactGeneratorSelection, GeneratorSelectionSource},
};
use crate::application::{
    generation_catalog_service::GenerationCatalogService,
    project_workflow_binding_service::{ProjectWorkflowBindingService, ProjectWorkflowBindingView},
    shot_service::ShotService,
};
use serde::Serialize;
use std::sync::Arc;

mod board;
pub use board::*;
mod context;
pub use context::*;
mod submission;
pub use submission::*;

pub struct ProductCreationFacade {
    artifacts: Option<Arc<crate::application::artifact_service::ArtifactService>>,
    catalog: Arc<GenerationCatalogService>,
    bindings: Arc<ProjectWorkflowBindingService>,
    shots: Arc<ShotService>,
    registry: Arc<crate::application::workflow_registry_service::WorkflowRegistryService>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratorCapabilities {
    duration_seconds: Option<GeneratorRange>,
    first_frame: bool,
    last_frame: bool,
    media_slots: Vec<GeneratorMediaSlot>,
    required_keys: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GeneratorRange {
    min: Option<f64>,
    max: Option<f64>,
    step: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GeneratorMediaSlot {
    key: String,
    kind: &'static str,
    min: usize,
    max: usize,
    ordered: bool,
}

fn capabilities(
    fields: &[crate::application::generation_catalog_service::FieldViewModel],
) -> GeneratorCapabilities {
    use crate::application::generation_catalog_service::FieldViewModel as Field;
    let mut result = GeneratorCapabilities::default();
    for field in fields {
        let single = |key: &str, kind, required| GeneratorMediaSlot {
            key: key.to_owned(),
            kind,
            min: usize::from(required),
            max: 1,
            ordered: true,
        };
        let plural = |key: &str, kind, min, max| GeneratorMediaSlot {
            key: key.to_owned(),
            kind,
            min,
            max,
            ordered: true,
        };
        let (key, required, slot) = match field {
            Field::Textarea { key, required, .. } => (key, required, None),
            Field::Integer {
                key,
                required,
                min,
                max,
                step,
                ..
            } => {
                if key == "duration_seconds" {
                    result.duration_seconds = Some(GeneratorRange {
                        min: min.map(|v| v as f64),
                        max: max.map(|v| v as f64),
                        step: step.map(|v| v as f64),
                    });
                }
                (key, required, None)
            }
            Field::Number {
                key,
                required,
                min,
                max,
                step,
                ..
            } => {
                if key == "duration_seconds" {
                    result.duration_seconds = Some(GeneratorRange {
                        min: *min,
                        max: *max,
                        step: *step,
                    });
                }
                (key, required, None)
            }
            Field::Image { key, required, .. } => {
                (key, required, Some(single(key, "image", *required)))
            }
            Field::Video { key, required, .. } => {
                (key, required, Some(single(key, "video", *required)))
            }
            Field::Audio { key, required, .. } => {
                (key, required, Some(single(key, "audio", *required)))
            }
            Field::Images {
                key,
                required,
                min_items,
                max_items,
                ..
            } => (
                key,
                required,
                Some(plural(key, "image", *min_items, *max_items)),
            ),
            Field::Videos {
                key,
                required,
                min_items,
                max_items,
                ..
            } => (
                key,
                required,
                Some(plural(key, "video", *min_items, *max_items)),
            ),
            Field::Audios {
                key,
                required,
                min_items,
                max_items,
                ..
            } => (
                key,
                required,
                Some(plural(key, "audio", *min_items, *max_items)),
            ),
            _ => continue,
        };
        if *required {
            result.required_keys.push(key.clone());
        }
        if let Some(slot) = slot {
            result.first_frame |= slot.kind == "image" && slot.key == "first_frame";
            result.last_frame |= slot.kind == "image" && slot.key == "last_frame";
            result.media_slots.push(slot);
        }
    }
    result
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratorOption {
    pub selection_ref: String,
    pub name: String,
    pub version: String,
    pub mode: String,
    pub media_kind: String,
    pub availability: bool,
    pub availability_reason: Option<String>,
    pub recommended: bool,
    pub selection_source: GeneratorSelectionSource,
    pub needs_confirmation: bool,
    pub capabilities: GeneratorCapabilities,
    pub fields: Vec<crate::application::generation_catalog_service::FieldViewModel>,
    pub persistent_inputs: bool,
    pub resolution_presets: Vec<super::h3_resolution::VideoResolutionPreset>,
}

impl ProductCreationFacade {
    pub fn new(
        catalog: Arc<GenerationCatalogService>,
        bindings: Arc<ProjectWorkflowBindingService>,
        shots: Arc<ShotService>,
        registry: Arc<crate::application::workflow_registry_service::WorkflowRegistryService>,
    ) -> Self {
        Self {
            artifacts: None,
            catalog,
            bindings,
            shots,
            registry,
        }
    }

    pub fn with_artifacts(
        mut self,
        artifacts: Arc<crate::application::artifact_service::ArtifactService>,
    ) -> Self {
        self.artifacts = Some(artifacts);
        self
    }

    pub async fn generators_list(
        &self,
        project_id: &str,
        shot_id: Option<&str>,
        stage: &str,
    ) -> Result<Vec<GeneratorOption>, ProductError> {
        let stage = match stage {
            "image" => "IMAGE",
            "video" => "VIDEO",
            _ => {
                return Err(ProductError::new(
                    "INVALID_INPUT",
                    "请选择图片或视频阶段。",
                    None,
                ))
            }
        };
        let config = self
            .bindings
            .get(project_id)
            .await
            .map_err(ProductError::binding)?;
        let default_pair = if stage == "VIDEO" {
            &config.video_default
        } else {
            &config.image_default
        };
        let default_pair = default_pair
            .as_ref()
            .map(|binding| ExactGeneratorSelection {
                workflow_version_id: binding.workflow_version_id.clone(),
                recipe_id: binding.recipe_id.clone(),
            });
        let mut selected: Vec<ProjectWorkflowBindingView> = config
            .image_default
            .into_iter()
            .chain(config.video_default)
            .chain(config.video_mode_overrides)
            .filter(|b| b.stage == stage)
            .collect();
        let shot = match shot_id {
            Some(id) => Some(self.shots.get(project_id, id).await.map_err(
                |error| match error {
                    crate::application::shot_service::ShotServiceError::NotFound(_) => {
                        ProductError::new(
                            "PROJECT_SCOPE_VIOLATION",
                            "无法访问此项目中的镜头。",
                            None,
                        )
                    }
                    crate::application::shot_service::ShotServiceError::InvalidInput(_) => {
                        ProductError::new("INVALID_INPUT", "镜头标识无效。", None)
                    }
                    other => ProductError::internal(other),
                },
            )?),
            None => None,
        };
        let shot_pair = shot
            .as_ref()
            .and_then(|s| {
                s.stage_configs
                    .iter()
                    .find(|c| c.stage == stage.to_ascii_lowercase())
            })
            .map(|c| (&c.workflow_version_id, &c.recipe_id));
        let catalog = self.catalog.list().await.map_err(ProductError::internal)?;
        let mut options = Vec::new();
        for generator in catalog {
            let media_kind = if generator.output_types.iter().any(|t| t == "video") {
                "video"
            } else if generator.output_types.iter().any(|t| t == "image") {
                "image"
            } else {
                continue;
            };
            if media_kind != stage.to_ascii_lowercase() {
                continue;
            }
            let pair = ExactGeneratorSelection {
                workflow_version_id: generator.workflow_version_id.clone(),
                recipe_id: generator.recipe_id.clone(),
            };
            let matching = selected
                .iter()
                .position(|binding| pair.matches(&binding.workflow_version_id, &binding.recipe_id));
            let selection_source =
                if shot_pair.is_some_and(|(version, recipe)| pair.matches(version, recipe)) {
                    GeneratorSelectionSource::Shot
                } else if default_pair.as_ref() == Some(&pair) {
                    GeneratorSelectionSource::ProjectDefault
                } else if matching.is_some() {
                    GeneratorSelectionSource::ProjectMode
                } else {
                    GeneratorSelectionSource::Catalog
                };
            let recommended = if let Some((v, r)) = shot_pair {
                *v == generator.workflow_version_id && *r == generator.recipe_id
            } else {
                matching.is_some()
            };
            let available = self
                .bindings
                .is_workflow_available_for_recipe(
                    &generator.workflow_version_id,
                    &generator.recipe_id,
                )
                .await
                .map_err(ProductError::binding)?;
            selected.retain(|b| {
                b.workflow_version_id != generator.workflow_version_id
                    || b.recipe_id != generator.recipe_id
            });
            let resolution_presets = if media_kind == "video" {
                self.catalog
                    .video_resolution_presets(&generator.workflow_version_id, &generator.recipe_id)
                    .await
                    .map_err(ProductError::internal)?
            } else {
                Vec::new()
            };
            options.push(GeneratorOption {
                selection_ref: pair.encode()?,
                name: generator.name,
                version: generator.recipe_version,
                mode: generator.mode,
                media_kind: media_kind.to_owned(),
                availability: available,
                availability_reason: (!available)
                    .then(|| "生成器当前不可用，请在高级工作流管理中检查。".to_owned()),
                recommended,
                selection_source,
                needs_confirmation: !available,
                capabilities: capabilities(&generator.fields),
                fields: generator.fields,
                persistent_inputs: media_kind == "video" && available,
                resolution_presets,
            });
        }
        // Existing bindings may refer to disabled historical generators absent
        // from the available catalog. Keep them visible without guessing identity.
        for binding in selected {
            let selection_source = if default_pair
                .as_ref()
                .is_some_and(|pair| pair.matches(&binding.workflow_version_id, &binding.recipe_id))
            {
                GeneratorSelectionSource::ProjectDefault
            } else {
                GeneratorSelectionSource::ProjectMode
            };
            let details = self
                .registry
                .get_saved_version_details(&binding.workflow_version_id)
                .await
                .map_err(ProductError::internal)?;
            if crate::application::product_runtime_scope::is_retired_h3_workflow(
                &details.workflow_id,
            ) {
                continue;
            }
            options.push(GeneratorOption {
                selection_ref: ExactGeneratorSelection {
                    workflow_version_id: binding.workflow_version_id,
                    recipe_id: binding.recipe_id,
                }
                .encode()?,
                name: details.name,
                version: details.workflow_version,
                mode: binding.mode,
                media_kind: stage.to_ascii_lowercase(),
                availability: false,
                availability_reason: Some("生成器已停用或不可用，请重新选择。".to_owned()),
                recommended: false,
                selection_source,
                needs_confirmation: true,
                capabilities: GeneratorCapabilities::default(),
                fields: Vec::new(),
                persistent_inputs: false,
                resolution_presets: Vec::new(),
            });
        }
        if let Some((version, recipe)) = shot_pair {
            let selection_ref = ExactGeneratorSelection {
                workflow_version_id: version.clone(),
                recipe_id: recipe.clone(),
            }
            .encode()?;
            if !options
                .iter()
                .any(|option| option.selection_ref == selection_ref)
            {
                let details = self
                    .registry
                    .get_saved_version_details(version)
                    .await
                    .map_err(ProductError::internal)?;
                if !crate::application::product_runtime_scope::is_retired_h3_workflow(
                    &details.workflow_id,
                ) {
                    options.push(GeneratorOption {
                        selection_ref,
                        name: details.name,
                        version: details.workflow_version,
                        mode: details.mode,
                        media_kind: stage.to_ascii_lowercase(),
                        availability: false,
                        availability_reason: Some(
                            "镜头所用的历史生成器当前不可用，请重新选择。".to_owned(),
                        ),
                        recommended: false,
                        selection_source: GeneratorSelectionSource::Shot,
                        needs_confirmation: true,
                        capabilities: GeneratorCapabilities::default(),
                        fields: Vec::new(),
                        persistent_inputs: false,
                        resolution_presets: Vec::new(),
                    });
                }
            }
        }
        Ok(options)
    }
}
