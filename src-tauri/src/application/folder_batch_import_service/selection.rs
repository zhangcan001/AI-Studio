//! Resolve the exact generator pair for folder input without scanning files or writing resources.
use super::*;

impl FolderBatchImportService {
    pub(super) fn classify_video_mode(workflow_id: &str, recipe_yaml: &str) -> Option<Mode> {
        use crate::application::shot_workflow_compatibility::{
            classify_shot_recipe, ShotVideoInputMode,
        };
        let recipe = crate::compiler::RecipeParser::parse(recipe_yaml).ok()?;
        let compat =
            classify_shot_recipe(crate::domain::ShotStage::Video, workflow_id, &recipe).ok()?;
        match compat.input_mode {
            ShotVideoInputMode::TextOnly => Some(Mode::Text),
            ShotVideoInputMode::SingleImage { ref key }
                if matches!(key.as_str(), "first_frame" | "image" | "reference_image") =>
            {
                Some(Mode::Image)
            }
            ShotVideoInputMode::FirstLast => Some(Mode::FirstLast),
            ShotVideoInputMode::ReferenceMedia => Some(Mode::Reference),
            ShotVideoInputMode::ReferenceImages { ref key, .. } if key == "reference_images" => {
                Some(Mode::Reference)
            }
            _ => None,
        }
    }
    pub(super) async fn resolve_software_video_generator(
        &self,
        project_id: &str,
        selected_ref: Option<&str>,
        has_images: bool,
    ) -> Result<(Option<(Mode, Generator)>, Option<String>), ImportFailure> {
        use crate::application::product::selection_ref::{
            active_exact_pair, ExactGeneratorSelection, GeneratorSelectionSource,
        };
        let explicit = selected_ref.map(str::trim).filter(|s| !s.is_empty());
        let exact = if let Some(raw_ref) = explicit {
            let pair = ExactGeneratorSelection::decode(raw_ref).map_err(|_| {
                failure(
                    "GENERATOR_UNAVAILABLE",
                    "请选择正式生成器，不能由名称猜测身份",
                )
            })?;
            Some((pair, GeneratorSelectionSource::Explicit))
        } else if let Some(bindings) = &self.project_bindings {
            let config = bindings.get(project_id).await.map_err(|_| {
                failure(
                    "GENERATOR_UNAVAILABLE",
                    "无法读取项目默认生成器。请检查项目设置。",
                )
            })?;
            config.video_default.map(|binding| {
                (
                    ExactGeneratorSelection {
                        workflow_version_id: binding.workflow_version_id,
                        recipe_id: binding.recipe_id,
                    },
                    GeneratorSelectionSource::ProjectDefault,
                )
            })
        } else {
            None
        };
        if let Some((pair, origin)) = exact {
            let def = active_exact_pair(self.definitions.as_ref(), self.admission.as_ref(), &pair)
                .await
                .map_err(|_| failure("GENERATOR_UNAVAILABLE", "无法核对原生成器的精确版本"))?;
            if let Some(mode) =
                def.and_then(|def| Self::classify_video_mode(&def.workflow_id, &def.recipe_yaml))
            {
                return Ok((
                    Some((
                        mode,
                        Generator {
                            workflow_version_id: pair.workflow_version_id,
                            recipe_id: pair.recipe_id,
                        },
                    )),
                    None,
                ));
            }
            return Ok((
                None,
                Some(
                    match origin {
                        GeneratorSelectionSource::ProjectDefault => {
                            "项目默认生成器已失效，不会自动替换。请明确选择可用生成器。"
                        }
                        _ => "所选生成器的原版本已失效或不支持此阶段。请明确重选。",
                    }
                    .to_owned(),
                ),
            ));
        }

        // Match folder media class before picking a preview default. A tie is
        // a real choice, not permission to use catalog order or a name alias.
        let available = self
            .definitions
            .list_available()
            .await
            .map_err(|_| failure("GENERATOR_UNAVAILABLE", "无法读取可用生成器列表"))?;
        let mut by_mode: BTreeMap<Mode, BTreeSet<(String, String)>> = BTreeMap::new();
        for def in available {
            let Some(mode) = Self::classify_video_mode(&def.workflow_id, &def.recipe_yaml) else {
                continue;
            };
            if (has_images && !matches!(mode, Mode::Image | Mode::Reference))
                || (!has_images && mode != Mode::Text)
            {
                continue;
            }
            let available = self
                .admission
                .is_available_for_new_generation(&def.workflow_version_id, &def.recipe_id)
                .await
                .map_err(|_| failure("GENERATOR_UNAVAILABLE", "无法核对候选生成器的可用性"))?;
            if available {
                by_mode
                    .entry(mode)
                    .or_default()
                    .insert((def.workflow_version_id, def.recipe_id));
            }
        }
        let preferred: &[Mode] = if has_images {
            &[Mode::Image, Mode::Reference]
        } else {
            &[Mode::Text]
        };
        for mode in preferred {
            if let Some(pairs) = by_mode.remove(mode) {
                if pairs.len() != 1 {
                    return Ok((
                        None,
                        Some("有多个同等级生成器符合当前素材，请明确选择后重新校验。".to_owned()),
                    ));
                }
                let (workflow_version_id, recipe_id) =
                    pairs.into_iter().next().expect("unique selection");
                return Ok((
                    Some((
                        mode.clone(),
                        Generator {
                            workflow_version_id,
                            recipe_id,
                        },
                    )),
                    None,
                ));
            }
        }
        Ok((
            None,
            Some("没有可自动选用的生成器，请明确选择与素材类型匹配的生成器。".to_owned()),
        ))
    }
}
