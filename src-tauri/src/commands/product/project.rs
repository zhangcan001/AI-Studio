use crate::{
    app_state::AppState,
    application::product::{
        creation_facade::{GeneratorOption, ProductCreationFacade},
        error::ProductError,
        project_facade::{
            GeneratorBindingSetRequest, GeneratorBindingSummary, ProductProjectFacade,
            ProjectOverview,
        },
    },
};
use tauri::State;

#[tauri::command(rename_all = "camelCase")]
pub async fn product_project_overview(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<ProjectOverview, ProductError> {
    let mut overview = ProductProjectFacade::new(state.projects.command_center.clone())
        .get_overview(&project_id)
        .await?;
    overview.generator_bindings = crate::application::product::project_facade::binding_summaries(
        state
            .projects
            .workflow_binding
            .get(&project_id)
            .await
            .map_err(ProductError::binding)?,
    )?;
    Ok(overview)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_generators_list(
    state: State<'_, AppState>,
    project_id: String,
    shot_id: Option<String>,
    stage: String,
) -> Result<Vec<GeneratorOption>, ProductError> {
    ProductCreationFacade::new(
        state.catalog.generation.clone(),
        state.projects.workflow_binding.clone(),
        state.shots.shot.clone(),
        state.workflow.registry.clone(),
    )
    .generators_list(&project_id, shot_id.as_deref(), &stage)
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_generator_binding_set(
    state: State<'_, AppState>,
    project_id: String,
    request: GeneratorBindingSetRequest,
) -> Result<Vec<GeneratorBindingSummary>, ProductError> {
    ProductProjectFacade::set_generator_binding(
        &state.projects.workflow_binding,
        &project_id,
        request,
    )
    .await
}

#[tauri::command]
pub async fn product_story_entity_list(
    state: State<'_, AppState>,
    project_id: String,
    kind: Option<String>,
) -> Result<Vec<crate::domain::story_entity::StoryEntity>, crate::error::AppError> {
    crate::commands::story_entities::product_story_entity_list(state, project_id, kind).await
}

#[tauri::command]
pub async fn product_story_entity_get(
    state: State<'_, AppState>,
    project_id: String,
    id: String,
) -> Result<crate::domain::story_entity::StoryEntity, crate::error::AppError> {
    crate::commands::story_entities::product_story_entity_get(state, project_id, id).await
}

#[tauri::command]
pub async fn product_story_entity_create(
    state: State<'_, AppState>,
    request: crate::commands::story_entities::StoryEntityCreateRequest,
) -> Result<crate::domain::story_entity::StoryEntity, crate::error::AppError> {
    crate::commands::story_entities::product_story_entity_create(state, request).await
}

#[tauri::command]
pub async fn product_story_entity_update(
    state: State<'_, AppState>,
    request: crate::commands::story_entities::StoryEntityUpdateRequest,
) -> Result<crate::domain::story_entity::StoryEntity, crate::error::AppError> {
    crate::commands::story_entities::product_story_entity_update(state, request).await
}

#[tauri::command]
pub async fn product_story_entity_delete(
    state: State<'_, AppState>,
    project_id: String,
    id: String,
) -> Result<(), crate::error::AppError> {
    crate::commands::story_entities::product_story_entity_delete(state, project_id, id).await
}

#[tauri::command]
pub async fn product_story_entity_list_for_shot(
    state: State<'_, AppState>,
    project_id: String,
    shot_id: String,
) -> Result<Vec<crate::domain::story_entity::StoryEntity>, crate::error::AppError> {
    crate::commands::story_entities::product_story_entity_list_for_shot(state, project_id, shot_id)
        .await
}

#[tauri::command]
pub async fn product_story_entity_bind_shot(
    state: State<'_, AppState>,
    request: crate::commands::story_entities::StoryEntityShotBindRequest,
) -> Result<Vec<crate::domain::story_entity::StoryEntity>, crate::error::AppError> {
    crate::commands::story_entities::product_story_entity_bind_shot(state, request).await
}

#[tauri::command]
pub async fn product_story_entity_composition_usage_get(
    state: State<'_, AppState>,
    project_id: String,
    shot_id: String,
) -> Result<crate::domain::story_entity::ShotCompositionUsage, crate::error::AppError> {
    crate::commands::story_entities::product_story_entity_composition_usage_get(
        state, project_id, shot_id,
    )
    .await
}

#[tauri::command]
pub async fn product_story_entity_composition_usage_set(
    state: State<'_, AppState>,
    request: crate::commands::story_entities::ShotCompositionUsageRequest,
) -> Result<crate::domain::story_entity::ShotCompositionUsage, crate::error::AppError> {
    crate::commands::story_entities::product_story_entity_composition_usage_set(state, request)
        .await
}

#[tauri::command]
pub async fn product_shot_prompt_sections_get(
    state: State<'_, AppState>,
    project_id: String,
    shot_id: String,
) -> Result<crate::domain::story_entity::ShotPromptSections, crate::error::AppError> {
    crate::commands::story_entities::product_shot_prompt_sections_get(state, project_id, shot_id)
        .await
}

#[tauri::command]
pub async fn product_shot_prompt_sections_set(
    state: State<'_, AppState>,
    request: crate::commands::story_entities::ShotPromptSectionsRequest,
) -> Result<crate::domain::story_entity::ShotPromptSections, crate::error::AppError> {
    crate::commands::story_entities::product_shot_prompt_sections_set(state, request).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_project_integrity_page(
    state: tauri::State<'_, crate::app_state::AppState>,
    request: crate::application::project_integrity_service::IntegrityQuery,
) -> Result<
    crate::application::project_integrity_service::IntegrityPage,
    crate::application::product::error::ProductError,
> {
    crate::application::project_integrity_service::project_integrity_page(
        state.projects.integrity.as_ref(),
        request,
    )
    .await
}
