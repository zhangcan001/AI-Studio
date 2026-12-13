use super::{format_datetime, map_domain_error, map_sqlx_error, parse_datetime, parse_json};
use crate::application::ports::{
    RepositoryError, ShotBulkData, ShotBulkRepository, ShotData, ShotGenerationLinkRecord,
    ShotRecord, ShotReferenceAssetRecord, ShotRepository, ShotStageConfigRecord,
    ShotStagePromptRecord,
};
use crate::domain::{validate_scalar_values, ShotStage};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{FromRow, Sqlite, SqlitePool, Transaction};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Clone)]
pub struct SqliteShotRepository {
    pool: SqlitePool,
}

async fn persist_shot_order(
    tx: &mut Transaction<'_, Sqlite>,
    project_id: &str,
    ordered_ids: &[String],
    now: &str,
) -> Result<(), RepositoryError> {
    let max_ordinal =
        sqlx::query_scalar::<_, Option<i64>>("SELECT MAX(ordinal) FROM shots WHERE project_id = ?")
            .bind(project_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(map_sqlx_error)?
            .unwrap_or(-1);
    let temporary_offset = max_ordinal
        .checked_add(1)
        .filter(|offset| max_ordinal.checked_add(*offset).is_some())
        .ok_or_else(|| RepositoryError::integrity("shot ordinal overflow"))?;
    sqlx::query("UPDATE shots SET ordinal = ordinal + ?, updated_at = ? WHERE project_id = ?")
        .bind(temporary_offset)
        .bind(now)
        .bind(project_id)
        .execute(&mut **tx)
        .await
        .map_err(map_sqlx_error)?;
    for (ordinal, shot_id) in ordered_ids.iter().enumerate() {
        sqlx::query("UPDATE shots SET ordinal = ?, updated_at = ? WHERE project_id = ? AND id = ?")
            .bind(
                i64::try_from(ordinal)
                    .map_err(|_| RepositoryError::integrity("shot ordinal overflow"))?,
            )
            .bind(now)
            .bind(project_id)
            .bind(shot_id)
            .execute(&mut **tx)
            .await
            .map_err(map_sqlx_error)?;
    }
    Ok(())
}

impl SqliteShotRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    async fn load_data(
        &self,
        project_id: &str,
        shot_id: &str,
    ) -> Result<Option<ShotData>, RepositoryError> {
        let shot = sqlx::query_as::<_, ShotRow>(
            "SELECT id, project_id, ordinal, name, prompt_text, prompt_entry_id,
                    prompt_version_id, selected_image_asset_id, selected_video_asset_id,
                    created_at, updated_at
             FROM shots WHERE project_id = ? AND id = ?",
        )
        .bind(project_id)
        .bind(shot_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        let Some(shot) = shot else {
            return Ok(None);
        };
        Ok(Some(self.load_related(shot).await?))
    }

    async fn load_related(&self, shot: ShotRow) -> Result<ShotData, RepositoryError> {
        let shot_id = shot.id.clone();
        let shot = shot.try_into_domain()?;
        let stage_rows = sqlx::query_as::<_, ShotStageConfigRow>(
            "SELECT shot_id, stage, workflow_version_id, recipe_id, scalar_values_json, updated_at
             FROM shot_stage_configs WHERE shot_id = ? ORDER BY stage",
        )
        .bind(&shot_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        let reference_rows = sqlx::query_as::<_, ShotReferenceRow>(
            "SELECT shot_id, stage, asset_id, ordinal
             FROM shot_reference_assets WHERE shot_id = ? ORDER BY stage, ordinal, asset_id",
        )
        .bind(&shot_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        let link_rows = sqlx::query_as::<_, ShotGenerationLinkRow>(
            "SELECT id, shot_id, stage, task_id, production_batch_item_id, created_at
             FROM shot_generation_links WHERE shot_id = ? ORDER BY created_at DESC, id DESC",
        )
        .bind(&shot_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        let prompt_rows = sqlx::query_as::<_, ShotStagePromptRow>(
            "SELECT shot_id, stage, prompt_text, prompt_entry_id,
                    prompt_version_id, updated_at
             FROM shot_stage_prompts WHERE shot_id = ? ORDER BY stage",
        )
        .bind(&shot_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        let stage_prompts = prompt_rows
            .into_iter()
            .map(ShotStagePromptRow::try_into_domain)
            .collect::<Result<Vec<_>, _>>()?;

        Ok(ShotData {
            shot: shot.clone(),
            stage_configs: stage_rows
                .into_iter()
                .map(ShotStageConfigRow::try_into_domain)
                .collect::<Result<Vec<_>, _>>()?,
            reference_assets: reference_rows
                .into_iter()
                .map(ShotReferenceRow::try_into_domain)
                .collect::<Result<Vec<_>, _>>()?,
            generation_links: link_rows
                .into_iter()
                .map(ShotGenerationLinkRow::try_into_domain)
                .collect::<Result<Vec<_>, _>>()?,
            stage_prompts: if stage_prompts.is_empty() {
                legacy_stage_prompts(&shot)
            } else {
                stage_prompts
            },
        })
    }

    async fn load_related_many(
        &self,
        shots: Vec<ShotRow>,
        project_id: &str,
    ) -> Result<Vec<ShotData>, RepositoryError> {
        if shots.is_empty() {
            return Ok(Vec::new());
        }

        let stage_rows = sqlx::query_as::<_, ShotStageConfigRow>(
            "SELECT c.shot_id, c.stage, c.workflow_version_id, c.recipe_id,
                    c.scalar_values_json, c.updated_at
             FROM shot_stage_configs c
             JOIN shots s ON s.id = c.shot_id
             WHERE s.project_id = ? ORDER BY c.shot_id, c.stage",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        let reference_rows = sqlx::query_as::<_, ShotReferenceRow>(
            "SELECT r.shot_id, r.stage, r.asset_id, r.ordinal
             FROM shot_reference_assets r
             JOIN shots s ON s.id = r.shot_id
             WHERE s.project_id = ? ORDER BY r.shot_id, r.stage, r.ordinal, r.asset_id",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        let link_rows = sqlx::query_as::<_, ShotGenerationLinkRow>(
            "SELECT l.id, l.shot_id, l.stage, l.task_id, l.production_batch_item_id,
                    l.created_at
             FROM shot_generation_links l
             JOIN shots s ON s.id = l.shot_id
             WHERE s.project_id = ? ORDER BY l.shot_id, l.created_at DESC, l.id DESC",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        let prompt_rows = sqlx::query_as::<_, ShotStagePromptRow>(
            "SELECT p.shot_id, p.stage, p.prompt_text, p.prompt_entry_id,
                    p.prompt_version_id, p.updated_at
             FROM shot_stage_prompts p
             JOIN shots s ON s.id = p.shot_id
             WHERE s.project_id = ? ORDER BY p.shot_id, p.stage",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;

        let mut stage_configs_by_shot = HashMap::<String, Vec<ShotStageConfigRecord>>::new();
        for row in stage_rows {
            let config = row.try_into_domain()?;
            stage_configs_by_shot
                .entry(config.shot_id.clone())
                .or_default()
                .push(config);
        }
        let mut references_by_shot = HashMap::<String, Vec<ShotReferenceAssetRecord>>::new();
        for row in reference_rows {
            let reference = row.try_into_domain()?;
            references_by_shot
                .entry(reference.shot_id.clone())
                .or_default()
                .push(reference);
        }
        let mut links_by_shot = HashMap::<String, Vec<ShotGenerationLinkRecord>>::new();
        for row in link_rows {
            let link = row.try_into_domain()?;
            links_by_shot
                .entry(link.shot_id.clone())
                .or_default()
                .push(link);
        }
        let mut prompts_by_shot = HashMap::<String, Vec<ShotStagePromptRecord>>::new();
        for row in prompt_rows {
            let prompt = row.try_into_domain()?;
            prompts_by_shot
                .entry(prompt.shot_id.clone())
                .or_default()
                .push(prompt);
        }

        shots
            .into_iter()
            .map(|row| {
                let shot = row.try_into_domain()?;
                let shot_id = shot.id.clone();
                let stage_prompts = prompts_by_shot
                    .remove(&shot_id)
                    .filter(|prompts| !prompts.is_empty())
                    .unwrap_or_else(|| legacy_stage_prompts(&shot));
                Ok(ShotData {
                    shot,
                    stage_configs: stage_configs_by_shot.remove(&shot_id).unwrap_or_default(),
                    stage_prompts,
                    reference_assets: references_by_shot.remove(&shot_id).unwrap_or_default(),
                    generation_links: links_by_shot.remove(&shot_id).unwrap_or_default(),
                })
            })
            .collect()
    }
}

#[async_trait]
impl ShotRepository for SqliteShotRepository {
    async fn list(&self, project_id: &str) -> Result<Vec<ShotData>, RepositoryError> {
        let rows = sqlx::query_as::<_, ShotRow>(
            "SELECT id, project_id, ordinal, name, prompt_text, prompt_entry_id,
                    prompt_version_id, selected_image_asset_id, selected_video_asset_id,
                    created_at, updated_at
             FROM shots WHERE project_id = ? ORDER BY ordinal ASC, id ASC",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        self.load_related_many(rows, project_id).await
    }

    async fn find(
        &self,
        project_id: &str,
        shot_id: &str,
    ) -> Result<Option<ShotData>, RepositoryError> {
        self.load_data(project_id, shot_id).await
    }

    async fn insert(&self, shot: &ShotRecord) -> Result<(), RepositoryError> {
        sqlx::query(
            "INSERT INTO shots
             (id, project_id, ordinal, name, prompt_text, prompt_entry_id, prompt_version_id,
              selected_image_asset_id, selected_video_asset_id, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&shot.id)
        .bind(&shot.project_id)
        .bind(shot.ordinal)
        .bind(&shot.name)
        .bind(&shot.prompt_text)
        .bind(&shot.prompt_entry_id)
        .bind(&shot.prompt_version_id)
        .bind(&shot.selected_image_asset_id)
        .bind(&shot.selected_video_asset_id)
        .bind(format_datetime(shot.created_at))
        .bind(format_datetime(shot.updated_at))
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        Ok(())
    }

    async fn clone_video_after(
        &self,
        project_id: &str,
        source_id: &str,
        new_id: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<ShotRecord>, RepositoryError> {
        let mut tx = super::begin_immediate(&self.pool).await?;
        let shots = sqlx::query_as::<_, (String, String, i64)>(
            "SELECT id, name, ordinal FROM shots WHERE project_id = ? ORDER BY ordinal, id",
        )
        .bind(project_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        let Some(source_index) = shots.iter().position(|(id, _, _)| id == source_id) else {
            return Ok(None);
        };
        let source_name = &shots[source_index].1;
        let root_name = source_name
            .rsplit_once("副本")
            .filter(|(_, suffix)| suffix.trim().chars().all(|c| c.is_ascii_digit()))
            .map_or(source_name.as_str(), |(base, _)| base)
            .trim_end();
        let root_name: String = if root_name.is_empty() {
            "镜头"
        } else {
            root_name
        }
        .chars()
        .take(64)
        .collect();
        let names = shots
            .iter()
            .map(|(_, name, _)| name.to_lowercase())
            .collect::<HashSet<_>>();
        let mut name = format!("{root_name} 副本");
        for index in 2.. {
            if !names.contains(&name.to_lowercase()) {
                break;
            }
            name = format!("{root_name} 副本 {index}");
        }
        let tail = shots
            .last()
            .and_then(|(_, _, ordinal)| ordinal.checked_add(1))
            .ok_or_else(|| RepositoryError::integrity("shot ordinal overflow"))?;
        let timestamp = format_datetime(now);
        let mut clone = sqlx::query_as::<_, ShotRow>(
            "INSERT INTO shots (id, project_id, ordinal, name, prompt_text, prompt_entry_id,
                prompt_version_id, created_at, updated_at, prompt_style, prompt_summary,
                prompt_soundscape, prompt_music)
             SELECT ?, project_id, ?, ?, prompt_text, prompt_entry_id, prompt_version_id,
                ?, ?, prompt_style, prompt_summary, prompt_soundscape, prompt_music
             FROM shots WHERE project_id = ? AND id = ?
             RETURNING id, project_id, ordinal, name, prompt_text, prompt_entry_id,
                prompt_version_id, selected_image_asset_id, selected_video_asset_id,
                created_at, updated_at",
        )
        .bind(new_id)
        .bind(tail)
        .bind(name)
        .bind(&timestamp)
        .bind(&timestamp)
        .bind(project_id)
        .bind(source_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_sqlx_error)?
        .try_into_domain()?;

        // Copy saved video settings verbatim, including historical exact pairs.
        // Generation still validates the current pair before admitting production.
        for statement in [
            "INSERT INTO shot_stage_configs
                (shot_id, stage, workflow_version_id, recipe_id, scalar_values_json, updated_at)
             SELECT ?, stage, workflow_version_id, recipe_id, scalar_values_json, ?
             FROM shot_stage_configs WHERE shot_id = ? AND stage = 'video'",
            "INSERT INTO shot_stage_prompts
                (shot_id, stage, prompt_text, prompt_entry_id, prompt_version_id, updated_at)
             SELECT ?, stage, prompt_text, prompt_entry_id, prompt_version_id, ?
             FROM shot_stage_prompts WHERE shot_id = ? AND stage = 'video'",
        ] {
            sqlx::query(statement)
                .bind(new_id)
                .bind(&timestamp)
                .bind(source_id)
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
        }
        sqlx::query(
            "INSERT INTO shot_reference_assets (shot_id, stage, asset_id, ordinal)
             SELECT ?, stage, asset_id, ordinal
             FROM shot_reference_assets WHERE shot_id = ? AND stage = 'video'",
        )
        .bind(new_id)
        .bind(source_id)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        sqlx::query(
            "INSERT INTO shot_story_entity_bindings
                (id, project_id, shot_id, entity_id, ordinal, created_at, updated_at, composition_usage)
             SELECT lower(hex(randomblob(16))), project_id, ?, entity_id, ordinal, ?, ?, composition_usage
             FROM shot_story_entity_bindings WHERE project_id = ? AND shot_id = ?",
        )
        .bind(new_id)
        .bind(&timestamp)
        .bind(&timestamp)
        .bind(project_id)
        .bind(source_id)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        sqlx::query(
            "INSERT INTO shot_video_input_sets
                (project_id, shot_id, workflow_version_id, recipe_id, instance_id, revision, updated_at)
             SELECT v.project_id, ?, v.workflow_version_id, v.recipe_id,
                    'vin_' || lower(hex(randomblob(16))), 1, ?
             FROM shot_video_input_sets v
             WHERE v.project_id = ? AND v.shot_id = ?
               AND (
                 EXISTS (
                   SELECT 1 FROM shot_stage_configs c
                   WHERE c.shot_id = v.shot_id AND c.stage = 'video'
                     AND c.workflow_version_id = v.workflow_version_id
                     AND c.recipe_id = v.recipe_id
                 )
                 OR NOT EXISTS (
                   SELECT 1 FROM shot_stage_configs c
                   WHERE c.shot_id = v.shot_id AND c.stage = 'video'
                 )
               )",
        )
        .bind(new_id)
        .bind(&timestamp)
        .bind(project_id)
        .bind(source_id)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        sqlx::query(
            "INSERT INTO shot_video_input_assets
                (project_id, shot_id, workflow_version_id, recipe_id, input_key, ordinal, asset_id)
             SELECT a.project_id, v.shot_id, a.workflow_version_id, a.recipe_id, a.input_key, a.ordinal, a.asset_id
             FROM shot_video_input_assets a
             JOIN shot_video_input_sets v ON v.project_id = a.project_id AND v.shot_id = ?
                AND v.workflow_version_id = a.workflow_version_id AND v.recipe_id = a.recipe_id
             WHERE a.project_id = ? AND a.shot_id = ?",
        )
        .bind(new_id)
        .bind(project_id)
        .bind(source_id)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;

        let mut ids = shots.into_iter().map(|(id, _, _)| id).collect::<Vec<_>>();
        let position = source_index + 1;
        ids.insert(position, new_id.to_owned());
        clone.ordinal = i64::try_from(position)
            .map_err(|_| RepositoryError::integrity("shot ordinal overflow"))?;
        persist_shot_order(&mut tx, project_id, &ids, &timestamp).await?;
        tx.commit().await.map_err(map_sqlx_error)?;
        Ok(Some(clone))
    }

    async fn update(&self, shot: &ShotRecord) -> Result<bool, RepositoryError> {
        let result = sqlx::query(
            "UPDATE shots SET name = ?, prompt_text = ?, prompt_entry_id = ?,
                    prompt_version_id = ?, updated_at = ?
             WHERE id = ? AND project_id = ?",
        )
        .bind(&shot.name)
        .bind(&shot.prompt_text)
        .bind(&shot.prompt_entry_id)
        .bind(&shot.prompt_version_id)
        .bind(format_datetime(shot.updated_at))
        .bind(&shot.id)
        .bind(&shot.project_id)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        Ok(result.rows_affected() == 1)
    }

    async fn delete(&self, project_id: &str, shot_id: &str) -> Result<bool, RepositoryError> {
        let result = sqlx::query(
            "DELETE FROM shots WHERE project_id = ? AND id = ?
               AND NOT EXISTS (
                   SELECT 1 FROM shot_generation_links l
                   JOIN production_batch_items i ON i.id = l.production_batch_item_id
                   JOIN production_batches b ON b.id = i.batch_id
                   WHERE l.shot_id = shots.id AND b.project_id = shots.project_id
                     AND i.status IN ('PENDING', 'DISPATCHING', 'DISPATCHED')
               )",
        )
        .bind(project_id)
        .bind(shot_id)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        Ok(result.rows_affected() == 1)
    }

    async fn reorder(
        &self,
        project_id: &str,
        ordered_ids: &[String],
        updated_at: DateTime<Utc>,
    ) -> Result<Vec<ShotRecord>, RepositoryError> {
        let mut transaction = super::begin_immediate(&self.pool).await?;
        let current = sqlx::query_scalar::<_, String>(
            "SELECT id FROM shots WHERE project_id = ? ORDER BY ordinal ASC, id ASC",
        )
        .bind(project_id)
        .fetch_all(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;
        if current.len() != ordered_ids.len()
            || ordered_ids.iter().collect::<HashSet<_>>().len() != ordered_ids.len()
            || ordered_ids.iter().any(|id| !current.contains(id))
        {
            return Err(RepositoryError::integrity(
                "shot reorder must contain every shot in this project exactly once",
            ));
        }

        persist_shot_order(
            &mut transaction,
            project_id,
            ordered_ids,
            &format_datetime(updated_at),
        )
        .await?;
        transaction.commit().await.map_err(map_sqlx_error)?;
        self.list(project_id)
            .await
            .map(|shots| shots.into_iter().map(|data| data.shot).collect())
    }

    async fn upsert_stage_config(
        &self,
        project_id: &str,
        config: &ShotStageConfigRecord,
    ) -> Result<(), RepositoryError> {
        let exists = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM shots WHERE id = ? AND project_id = ?",
        )
        .bind(&config.shot_id)
        .bind(project_id)
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        if exists == 0 {
            return Err(RepositoryError::not_found("shot", &config.shot_id));
        }
        validate_scalar_values(&config.scalar_values)
            .map_err(|error| map_domain_error("shot scalar values", error))?;
        sqlx::query(
            "INSERT INTO shot_stage_configs
             (shot_id, stage, workflow_version_id, recipe_id, scalar_values_json, updated_at)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT(shot_id, stage) DO UPDATE SET
               workflow_version_id = excluded.workflow_version_id,
               recipe_id = excluded.recipe_id,
               scalar_values_json = excluded.scalar_values_json,
               updated_at = excluded.updated_at",
        )
        .bind(&config.shot_id)
        .bind(config.stage.as_str())
        .bind(&config.workflow_version_id)
        .bind(&config.recipe_id)
        .bind(config.scalar_values.to_string())
        .bind(format_datetime(config.updated_at))
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        Ok(())
    }

    async fn replace_reference_assets(
        &self,
        project_id: &str,
        shot_id: &str,
        stage: ShotStage,
        asset_ids: &[String],
    ) -> Result<(), RepositoryError> {
        if asset_ids.iter().collect::<HashSet<_>>().len() != asset_ids.len() {
            return Err(RepositoryError::integrity(
                "shot reference assets must not contain duplicates",
            ));
        }
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;
        let shot_exists = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM shots WHERE id = ? AND project_id = ?",
        )
        .bind(shot_id)
        .bind(project_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;
        if shot_exists == 0 {
            return Err(RepositoryError::not_found("shot", shot_id));
        }
        for asset_id in asset_ids {
            let compatible = sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM assets WHERE id = ? AND project_id = ? AND type = 'image'",
            )
            .bind(asset_id)
            .bind(project_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(map_sqlx_error)?;
            if compatible == 0 {
                return Err(RepositoryError::integrity(format!(
                    "shot {stage:?} reference asset {asset_id} is missing, cross-project, or not an image"
                )));
            }
        }
        sqlx::query("DELETE FROM shot_reference_assets WHERE shot_id = ? AND stage = ?")
            .bind(shot_id)
            .bind(stage.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(map_sqlx_error)?;
        for (ordinal, asset_id) in asset_ids.iter().enumerate() {
            sqlx::query(
                "INSERT INTO shot_reference_assets (shot_id, stage, asset_id, ordinal)
                 VALUES (?, ?, ?, ?)",
            )
            .bind(shot_id)
            .bind(stage.as_str())
            .bind(asset_id)
            .bind(
                i64::try_from(ordinal)
                    .map_err(|_| RepositoryError::integrity("shot reference ordinal overflow"))?,
            )
            .execute(&mut *transaction)
            .await
            .map_err(map_sqlx_error)?;
        }
        transaction.commit().await.map_err(map_sqlx_error)?;
        Ok(())
    }

    async fn select_image(
        &self,
        project_id: &str,
        shot_id: &str,
        asset_id: &str,
    ) -> Result<(), RepositoryError> {
        select_asset(
            &self.pool,
            project_id,
            shot_id,
            asset_id,
            ShotStage::Image,
            false,
        )
        .await
    }

    async fn select_video(
        &self,
        project_id: &str,
        shot_id: &str,
        asset_id: &str,
    ) -> Result<(), RepositoryError> {
        select_asset(
            &self.pool,
            project_id,
            shot_id,
            asset_id,
            ShotStage::Video,
            false,
        )
        .await
    }

    async fn select_result_checked(
        &self,
        project_id: &str,
        shot_id: &str,
        stage: ShotStage,
        asset_id: &str,
        require_source: bool,
    ) -> Result<(), RepositoryError> {
        select_asset(
            &self.pool,
            project_id,
            shot_id,
            asset_id,
            stage,
            require_source,
        )
        .await
    }

    async fn link_generation(
        &self,
        project_id: &str,
        shot_id: &str,
        stage: ShotStage,
        task_id: &str,
        production_batch_item_id: Option<&str>,
        created_at: DateTime<Utc>,
    ) -> Result<ShotGenerationLinkRecord, RepositoryError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;
        let shot_exists = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM shots WHERE id = ? AND project_id = ?",
        )
        .bind(shot_id)
        .bind(project_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;
        if shot_exists == 0 {
            return Err(RepositoryError::not_found("shot", shot_id));
        }
        let task_project =
            sqlx::query_scalar::<_, String>("SELECT project_id FROM tasks WHERE id = ?")
                .bind(task_id)
                .fetch_optional(&mut *transaction)
                .await
                .map_err(map_sqlx_error)?
                .ok_or_else(|| RepositoryError::not_found("task", task_id))?;
        if task_project != project_id {
            return Err(RepositoryError::integrity(
                "shot generation task belongs to another project",
            ));
        }
        if let Some(item_id) = production_batch_item_id {
            let item_project = sqlx::query_scalar::<_, String>(
                "SELECT b.project_id FROM production_batch_items i
                 JOIN production_batches b ON b.id = i.batch_id WHERE i.id = ?",
            )
            .bind(item_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(map_sqlx_error)?
            .ok_or_else(|| RepositoryError::not_found("production batch item", item_id))?;
            if item_project != project_id {
                return Err(RepositoryError::integrity(
                    "shot generation batch item belongs to another project",
                ));
            }
        }
        let link = ShotGenerationLinkRecord {
            id: format!("sgl_{}", Uuid::new_v4()),
            shot_id: shot_id.to_owned(),
            stage,
            task_id: Some(task_id.to_owned()),
            production_batch_item_id: production_batch_item_id.map(str::to_owned),
            created_at,
        };
        sqlx::query(
            "INSERT INTO shot_generation_links
             (id, shot_id, stage, task_id, production_batch_item_id, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&link.id)
        .bind(&link.shot_id)
        .bind(link.stage.as_str())
        .bind(&link.task_id)
        .bind(&link.production_batch_item_id)
        .bind(format_datetime(link.created_at))
        .execute(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;
        transaction.commit().await.map_err(map_sqlx_error)?;
        Ok(link)
    }
}

#[async_trait]
impl ShotBulkRepository for SqliteShotRepository {
    async fn list_bulk_data(&self, project_id: &str) -> Result<Vec<ShotBulkData>, RepositoryError> {
        let shots = self.list(project_id).await?;
        let prompt_rows = sqlx::query_as::<_, ShotStagePromptRow>(
            "SELECT p.shot_id, p.stage, p.prompt_text, p.prompt_entry_id,
                    p.prompt_version_id, p.updated_at
             FROM shot_stage_prompts p
             JOIN shots s ON s.id = p.shot_id
             WHERE s.project_id = ?
             ORDER BY p.shot_id, p.stage",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        let mut prompts_by_shot =
            std::collections::HashMap::<String, Vec<ShotStagePromptRecord>>::new();
        for row in prompt_rows {
            let prompt = row.try_into_domain()?;
            prompts_by_shot
                .entry(prompt.shot_id.clone())
                .or_default()
                .push(prompt);
        }
        Ok(shots
            .into_iter()
            .map(|data| {
                let mut stage_prompts = prompts_by_shot.remove(&data.shot.id).unwrap_or_default();
                // Direct legacy fixtures may insert a Shot after migration 019
                // without inserting stage rows. Keep them readable using the
                // old snapshot as a compatibility fallback.
                if stage_prompts.is_empty() {
                    stage_prompts = [ShotStage::Image, ShotStage::Video]
                        .into_iter()
                        .map(|stage| ShotStagePromptRecord {
                            shot_id: data.shot.id.clone(),
                            stage,
                            prompt_text: data.shot.prompt_text.clone(),
                            prompt_entry_id: data.shot.prompt_entry_id.clone(),
                            prompt_version_id: data.shot.prompt_version_id.clone(),
                            updated_at: data.shot.updated_at,
                        })
                        .collect();
                }
                ShotBulkData {
                    shot: data.shot,
                    stage_configs: data.stage_configs,
                    stage_prompts,
                }
            })
            .collect())
    }

    async fn insert_shots_atomic(
        &self,
        project_id: &str,
        shots: &[ShotRecord],
        stage_prompts: &[ShotStagePromptRecord],
    ) -> Result<(), RepositoryError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;
        let entered = super::folder_import_journal::enter_author(&mut transaction).await?;
        let mut shot_ids = HashSet::new();
        let existing_names =
            sqlx::query_scalar::<_, String>("SELECT name FROM shots WHERE project_id = ?")
                .bind(project_id)
                .fetch_all(&mut *transaction)
                .await
                .map_err(map_sqlx_error)?;
        let mut shot_names = existing_names
            .into_iter()
            .map(|name| name.trim().to_lowercase())
            .collect::<HashSet<_>>();
        for shot in shots {
            if shot.project_id != project_id || !shot_ids.insert(shot.id.clone()) {
                return Err(RepositoryError::integrity(
                    "bulk shot insert contains an invalid or duplicate shot",
                ));
            }
            if !shot_names.insert(shot.name.trim().to_lowercase()) {
                return Err(RepositoryError::integrity(
                    "bulk shot insert contains a duplicate shot name",
                ));
            }
            sqlx::query(
                "INSERT INTO shots
                 (id, project_id, ordinal, name, prompt_text, prompt_entry_id, prompt_version_id,
                  selected_image_asset_id, selected_video_asset_id, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&shot.id)
            .bind(&shot.project_id)
            .bind(shot.ordinal)
            .bind(&shot.name)
            .bind(&shot.prompt_text)
            .bind(&shot.prompt_entry_id)
            .bind(&shot.prompt_version_id)
            .bind(&shot.selected_image_asset_id)
            .bind(&shot.selected_video_asset_id)
            .bind(format_datetime(shot.created_at))
            .bind(format_datetime(shot.updated_at))
            .execute(&mut *transaction)
            .await
            .map_err(map_sqlx_error)?;
        }
        insert_stage_prompts(&mut transaction, project_id, stage_prompts).await?;
        super::folder_import_journal::leave_author(&mut transaction, entered).await?;
        transaction.commit().await.map_err(map_sqlx_error)
    }

    async fn update_stage_prompts_atomic(
        &self,
        project_id: &str,
        updates: &[ShotStagePromptRecord],
    ) -> Result<(), RepositoryError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;
        let entered = super::folder_import_journal::enter_author(&mut transaction).await?;
        insert_stage_prompts(&mut transaction, project_id, updates).await?;
        super::folder_import_journal::leave_author(&mut transaction, entered).await?;
        transaction.commit().await.map_err(map_sqlx_error)
    }

    async fn update_shot_with_stage_prompts(
        &self,
        shot: &ShotRecord,
        stage_prompts: &[ShotStagePromptRecord],
    ) -> Result<bool, RepositoryError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;
        let result = sqlx::query(
            "UPDATE shots SET name = ?, prompt_text = ?, prompt_entry_id = ?,
                    prompt_version_id = ?, updated_at = ?
             WHERE id = ? AND project_id = ?",
        )
        .bind(&shot.name)
        .bind(&shot.prompt_text)
        .bind(&shot.prompt_entry_id)
        .bind(&shot.prompt_version_id)
        .bind(format_datetime(shot.updated_at))
        .bind(&shot.id)
        .bind(&shot.project_id)
        .execute(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;
        if result.rows_affected() != 1 {
            return Ok(false);
        }
        if !stage_prompts.is_empty() {
            insert_stage_prompts(&mut transaction, &shot.project_id, stage_prompts).await?;
        }
        transaction.commit().await.map_err(map_sqlx_error)?;
        Ok(true)
    }

    async fn upsert_stage_configs_atomic(
        &self,
        project_id: &str,
        configs: &[ShotStageConfigRecord],
        prompt_updates: &[ShotStagePromptRecord],
    ) -> Result<(), RepositoryError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;
        let entered = super::folder_import_journal::enter_author(&mut transaction).await?;
        for config in configs {
            let exists = sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM shots WHERE id = ? AND project_id = ?",
            )
            .bind(&config.shot_id)
            .bind(project_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(map_sqlx_error)?;
            if exists == 0 {
                return Err(RepositoryError::not_found("shot", &config.shot_id));
            }
            validate_scalar_values(&config.scalar_values)
                .map_err(|error| map_domain_error("shot scalar values", error))?;
            sqlx::query(
                "INSERT INTO shot_stage_configs
                 (shot_id, stage, workflow_version_id, recipe_id, scalar_values_json, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?)
                 ON CONFLICT(shot_id, stage) DO UPDATE SET
                   workflow_version_id = excluded.workflow_version_id,
                   recipe_id = excluded.recipe_id,
                   scalar_values_json = excluded.scalar_values_json,
                   updated_at = excluded.updated_at",
            )
            .bind(&config.shot_id)
            .bind(config.stage.as_str())
            .bind(&config.workflow_version_id)
            .bind(&config.recipe_id)
            .bind(config.scalar_values.to_string())
            .bind(format_datetime(config.updated_at))
            .execute(&mut *transaction)
            .await
            .map_err(map_sqlx_error)?;
        }
        insert_stage_prompts(&mut transaction, project_id, prompt_updates).await?;
        super::folder_import_journal::leave_author(&mut transaction, entered).await?;
        transaction.commit().await.map_err(map_sqlx_error)
    }
}

pub(super) async fn insert_stage_prompts(
    transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    project_id: &str,
    prompts: &[ShotStagePromptRecord],
) -> Result<(), RepositoryError> {
    let mut seen = HashSet::new();
    for prompt in prompts {
        if !seen.insert((prompt.shot_id.clone(), prompt.stage)) {
            return Err(RepositoryError::integrity(
                "bulk stage prompt updates must not contain duplicate shot/stage pairs",
            ));
        }
        let exists = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM shots WHERE id = ? AND project_id = ?",
        )
        .bind(&prompt.shot_id)
        .bind(project_id)
        .fetch_one(&mut **transaction)
        .await
        .map_err(map_sqlx_error)?;
        if exists == 0 {
            return Err(RepositoryError::not_found("shot", &prompt.shot_id));
        }
        sqlx::query(
            "INSERT INTO shot_stage_prompts
             (shot_id, stage, prompt_text, prompt_entry_id, prompt_version_id, updated_at)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT(shot_id, stage) DO UPDATE SET
               prompt_text = excluded.prompt_text,
               prompt_entry_id = excluded.prompt_entry_id,
               prompt_version_id = excluded.prompt_version_id,
               updated_at = excluded.updated_at",
        )
        .bind(&prompt.shot_id)
        .bind(prompt.stage.as_str())
        .bind(&prompt.prompt_text)
        .bind(&prompt.prompt_entry_id)
        .bind(&prompt.prompt_version_id)
        .bind(format_datetime(prompt.updated_at))
        .execute(&mut **transaction)
        .await
        .map_err(map_sqlx_error)?;
    }
    Ok(())
}

async fn select_asset(
    pool: &SqlitePool,
    project_id: &str,
    shot_id: &str,
    asset_id: &str,
    stage: ShotStage,
    require_source: bool,
) -> Result<(), RepositoryError> {
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(map_sqlx_error)?;
    let asset_type = if stage == ShotStage::Image {
        "image"
    } else {
        "video"
    };
    let shot_exists =
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM shots WHERE id = ? AND project_id = ?")
            .bind(shot_id)
            .bind(project_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(map_sqlx_error)?;
    if shot_exists == 0 {
        return Err(RepositoryError::not_found("shot", shot_id));
    }
    let asset_exists = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM assets WHERE id = ? AND project_id = ? AND type = ?",
    )
    .bind(asset_id)
    .bind(project_id)
    .bind(asset_type)
    .fetch_one(&mut *transaction)
    .await
    .map_err(map_sqlx_error)?;
    if asset_exists == 0 {
        return Err(RepositoryError::integrity(format!(
            "selected {asset_type} asset is missing or belongs to another project"
        )));
    }
    let rejected: i64 = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM artifact_reviews
          WHERE project_id = ? AND artifact_id = ? AND decision = 'REJECTED')",
    )
    .bind(project_id)
    .bind(asset_id)
    .fetch_one(&mut *transaction)
    .await
    .map_err(map_sqlx_error)?;
    if rejected != 0 {
        return Err(RepositoryError::integrity("RESULT_REJECTED"));
    }
    if require_source {
        let linked: i64 = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM assets a
              JOIN shot_generation_links g ON g.task_id = a.source_task_id
              WHERE a.id = ? AND a.project_id = ? AND g.shot_id = ? AND g.stage = ?)",
        )
        .bind(asset_id)
        .bind(project_id)
        .bind(shot_id)
        .bind(stage.as_str())
        .fetch_one(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;
        if linked == 0 {
            return Err(RepositoryError::integrity("RESULT_SOURCE_CHANGED"));
        }
    }
    if stage == ShotStage::Image {
        sqlx::query(
            "UPDATE shots SET selected_image_asset_id = ?, selected_video_asset_id = NULL
             WHERE id = ? AND project_id = ?",
        )
        .bind(asset_id)
        .bind(shot_id)
        .bind(project_id)
        .execute(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;
    } else {
        sqlx::query("UPDATE shots SET selected_video_asset_id = ? WHERE id = ? AND project_id = ?")
            .bind(asset_id)
            .bind(shot_id)
            .bind(project_id)
            .execute(&mut *transaction)
            .await
            .map_err(map_sqlx_error)?;
    }
    transaction.commit().await.map_err(map_sqlx_error)?;
    Ok(())
}

#[derive(FromRow)]
struct ShotRow {
    id: String,
    project_id: String,
    ordinal: i64,
    name: String,
    prompt_text: String,
    prompt_entry_id: Option<String>,
    prompt_version_id: Option<String>,
    selected_image_asset_id: Option<String>,
    selected_video_asset_id: Option<String>,
    created_at: String,
    updated_at: String,
}

impl ShotRow {
    fn try_into_domain(self) -> Result<ShotRecord, RepositoryError> {
        Ok(ShotRecord {
            id: self.id,
            project_id: self.project_id,
            ordinal: self.ordinal,
            name: self.name,
            prompt_text: self.prompt_text,
            prompt_entry_id: self.prompt_entry_id,
            prompt_version_id: self.prompt_version_id,
            selected_image_asset_id: self.selected_image_asset_id,
            selected_video_asset_id: self.selected_video_asset_id,
            created_at: parse_datetime("shot.created_at", &self.created_at)?,
            updated_at: parse_datetime("shot.updated_at", &self.updated_at)?,
        })
    }
}

#[derive(FromRow)]
struct ShotStageConfigRow {
    shot_id: String,
    stage: String,
    workflow_version_id: String,
    recipe_id: String,
    scalar_values_json: String,
    updated_at: String,
}

impl ShotStageConfigRow {
    fn try_into_domain(self) -> Result<ShotStageConfigRecord, RepositoryError> {
        let scalar_values = parse_json("shot scalar values", Some(&self.scalar_values_json))?
            .ok_or_else(|| RepositoryError::serialization("shot scalar values", "missing value"))?;
        validate_scalar_values(&scalar_values)
            .map_err(|error| map_domain_error("shot scalar values", error))?;
        Ok(ShotStageConfigRecord {
            shot_id: self.shot_id,
            stage: ShotStage::try_from_str(&self.stage)
                .map_err(|error| map_domain_error("shot stage", error))?,
            workflow_version_id: self.workflow_version_id,
            recipe_id: self.recipe_id,
            scalar_values,
            updated_at: parse_datetime("shot stage updated_at", &self.updated_at)?,
        })
    }
}

#[derive(FromRow)]
struct ShotReferenceRow {
    shot_id: String,
    stage: String,
    asset_id: String,
    ordinal: i64,
}

#[derive(FromRow)]
struct ShotStagePromptRow {
    shot_id: String,
    stage: String,
    prompt_text: String,
    prompt_entry_id: Option<String>,
    prompt_version_id: Option<String>,
    updated_at: String,
}

impl ShotStagePromptRow {
    fn try_into_domain(self) -> Result<ShotStagePromptRecord, RepositoryError> {
        Ok(ShotStagePromptRecord {
            shot_id: self.shot_id,
            stage: ShotStage::try_from_str(&self.stage)
                .map_err(|error| map_domain_error("shot prompt stage", error))?,
            prompt_text: self.prompt_text,
            prompt_entry_id: self.prompt_entry_id,
            prompt_version_id: self.prompt_version_id,
            updated_at: parse_datetime("shot stage prompt updated_at", &self.updated_at)?,
        })
    }
}

impl ShotReferenceRow {
    fn try_into_domain(self) -> Result<ShotReferenceAssetRecord, RepositoryError> {
        Ok(ShotReferenceAssetRecord {
            shot_id: self.shot_id,
            stage: ShotStage::try_from_str(&self.stage)
                .map_err(|error| map_domain_error("shot reference stage", error))?,
            asset_id: self.asset_id,
            ordinal: self.ordinal,
        })
    }
}

#[derive(FromRow)]
struct ShotGenerationLinkRow {
    id: String,
    shot_id: String,
    stage: String,
    task_id: Option<String>,
    production_batch_item_id: Option<String>,
    created_at: String,
}

impl ShotGenerationLinkRow {
    fn try_into_domain(self) -> Result<ShotGenerationLinkRecord, RepositoryError> {
        Ok(ShotGenerationLinkRecord {
            id: self.id,
            shot_id: self.shot_id,
            stage: ShotStage::try_from_str(&self.stage)
                .map_err(|error| map_domain_error("shot generation stage", error))?,
            task_id: self.task_id,
            production_batch_item_id: self.production_batch_item_id,
            created_at: parse_datetime("shot generation created_at", &self.created_at)?,
        })
    }
}

fn legacy_stage_prompts(shot: &ShotRecord) -> Vec<ShotStagePromptRecord> {
    [ShotStage::Image, ShotStage::Video]
        .into_iter()
        .map(|stage| ShotStagePromptRecord {
            shot_id: shot.id.clone(),
            stage,
            prompt_text: shot.prompt_text.clone(),
            prompt_entry_id: shot.prompt_entry_id.clone(),
            prompt_version_id: shot.prompt_version_id.clone(),
            updated_at: shot.updated_at,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::SqliteShotRepository;
    use crate::application::ports::{
        ShotBatchRepository, ShotBulkRepository, ShotRecord, ShotRepository, ShotStageConfigRecord,
    };
    use crate::domain::ShotStage;
    use crate::infrastructure::database::{
        initialize,
        repositories::{test_support, SqliteProductionQueueRepository},
    };
    use chrono::Utc;
    use serde_json::json;
    use tempfile::tempdir;

    fn shot(id: &str, project_id: &str, ordinal: i64) -> ShotRecord {
        let now = Utc::now();
        ShotRecord {
            id: id.to_owned(),
            project_id: project_id.to_owned(),
            ordinal,
            name: format!("镜头 {ordinal}"),
            prompt_text: "测试 Prompt".to_owned(),
            prompt_entry_id: None,
            prompt_version_id: None,
            selected_image_asset_id: None,
            selected_video_asset_id: None,
            created_at: now,
            updated_at: now,
        }
    }

    async fn insert_asset(pool: &sqlx::SqlitePool, id: &str, project_id: &str, kind: &str) {
        sqlx::query(
            "INSERT INTO assets
             (id, project_id, type, category, name, original_name, storage_path, sha256,
              mime_type, width, height, file_size, metadata_json, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(project_id)
        .bind(kind)
        .bind(format!("source_{kind}"))
        .bind(id)
        .bind(id)
        .bind(format!("C:/{id}"))
        .bind("hash")
        .bind(if kind == "image" {
            "image/png"
        } else {
            "video/mp4"
        })
        .bind(1_i64)
        .bind(1_i64)
        .bind(1_i64)
        .bind("{}")
        .bind("2026-01-01T00:00:00Z")
        .bind("2026-01-01T00:00:00Z")
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn shot_repository_is_project_scoped_and_reorders_atomically() {
        let directory = tempdir().unwrap();
        let pool = initialize(&directory.path().join("app.db")).await.unwrap();
        test_support::seed_task_dependencies(&pool).await;
        sqlx::query(
            "INSERT INTO projects (id, name, root_path, created_at, updated_at)
             VALUES ('project-2', 'Project 2', 'C:/project-2', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let repository = SqliteShotRepository::new(pool.clone());
        repository
            .insert(&shot("sht-1", "project-1", 0))
            .await
            .unwrap();
        repository
            .insert(&shot("sht-2", "project-1", 1))
            .await
            .unwrap();
        repository
            .insert(&shot("sht-3", "project-2", 0))
            .await
            .unwrap();

        let ordered = repository
            .reorder(
                "project-1",
                &["sht-2".to_owned(), "sht-1".to_owned()],
                Utc::now(),
            )
            .await
            .unwrap();
        assert_eq!(
            ordered
                .iter()
                .map(|shot| shot.id.as_str())
                .collect::<Vec<_>>(),
            ["sht-2", "sht-1"]
        );
        assert_eq!(repository.list("project-2").await.unwrap().len(), 1);
        assert!(repository
            .reorder(
                "project-1",
                &["sht-3".to_owned(), "sht-2".to_owned()],
                Utc::now()
            )
            .await
            .is_err());

        repository
            .upsert_stage_config(
                "project-1",
                &ShotStageConfigRecord {
                    shot_id: "sht-1".to_owned(),
                    stage: ShotStage::Image,
                    workflow_version_id: "workflow-version-1".to_owned(),
                    recipe_id: "recipe-1".to_owned(),
                    scalar_values: json!({"steps": {"type": "integer", "value": 4}}),
                    updated_at: Utc::now(),
                },
            )
            .await
            .unwrap();
        let data = repository
            .find("project-1", "sht-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(data.stage_configs[0].stage, ShotStage::Image);
        assert!(repository
            .find("project-2", "sht-1")
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn clone_video_shot_copies_exact_saved_inputs_and_rolls_back_a_failed_reorder() {
        let directory = tempdir().unwrap();
        let pool = initialize(&directory.path().join("app.db")).await.unwrap();
        test_support::seed_task_dependencies(&pool).await;
        let repository = SqliteShotRepository::new(pool.clone());
        repository
            .insert(&shot("sht-source", "project-1", 2))
            .await
            .unwrap();
        repository
            .insert(&shot("sht-next", "project-1", 7))
            .await
            .unwrap();
        insert_asset(&pool, "frame", "project-1", "image").await;
        insert_asset(&pool, "result", "project-1", "video").await;
        repository
            .select_video("project-1", "sht-source", "result")
            .await
            .unwrap();
        repository.upsert_stage_config("project-1", &ShotStageConfigRecord {
            shot_id: "sht-source".into(),
            stage: ShotStage::Video,
            workflow_version_id: "workflow-version-1".into(),
            recipe_id: "recipe-1".into(),
            scalar_values: json!({"width":{"type":"integer","value":1280},"height":{"type":"integer","value":736}}),
            updated_at: Utc::now(),
        }).await.unwrap();
        repository
            .replace_reference_assets(
                "project-1",
                "sht-source",
                ShotStage::Video,
                &["frame".into()],
            )
            .await
            .unwrap();
        for statement in [
            "UPDATE shots SET prompt_style = 'cinematic' WHERE id = 'sht-source'",
            "INSERT INTO shot_stage_prompts (shot_id, stage, prompt_text, updated_at)
             VALUES ('sht-source', 'video', 'motion', '2026-01-01T00:00:00Z')",
            "INSERT INTO story_entities (id, project_id, kind, name, description, created_at, updated_at)
             VALUES ('comp', 'project-1', 'composition', 'Composition', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            "INSERT INTO shot_story_entity_bindings
                (id, project_id, shot_id, entity_id, ordinal, created_at, updated_at, composition_usage)
             VALUES ('bound', 'project-1', 'sht-source', 'comp', 0, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 'opening')",
            "INSERT INTO shot_video_input_sets VALUES
                ('project-1', 'sht-source', 'workflow-version-1', 'recipe-1', 'vin_source', 3, '2026-01-01T00:00:00Z')",
            "INSERT INTO shot_video_input_assets VALUES
                ('project-1', 'sht-source', 'workflow-version-1', 'recipe-1', 'first_frame', 0, 'frame')",
            "CREATE TRIGGER fail_clone_order BEFORE UPDATE OF ordinal ON shots
             WHEN NEW.id = 'sht-bad-copy' AND NEW.ordinal = 1
             BEGIN SELECT RAISE(ABORT, 'clone reorder failure'); END",
        ] {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        assert!(repository
            .clone_video_after("project-1", "sht-source", "sht-bad-copy", Utc::now())
            .await
            .is_err());
        let before = repository.list("project-1").await.unwrap();
        assert_eq!(
            before
                .iter()
                .map(|item| item.shot.ordinal)
                .collect::<Vec<_>>(),
            [2, 7]
        );
        assert!(repository
            .clone_video_after("foreign", "sht-source", "sht-foreign-copy", Utc::now())
            .await
            .unwrap()
            .is_none());

        let copied = repository
            .clone_video_after("project-1", "sht-source", "sht-copy", Utc::now())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(copied.ordinal, 1);
        assert_eq!(copied.name, "镜头 2 副本");
        assert!(copied.selected_video_asset_id.is_none());
        let after = repository.list("project-1").await.unwrap();
        assert_eq!(
            after
                .iter()
                .map(|item| item.shot.id.as_str())
                .collect::<Vec<_>>(),
            ["sht-source", "sht-copy", "sht-next"]
        );
        let clone = &after[1];
        assert_eq!(
            clone.stage_configs[0].workflow_version_id,
            "workflow-version-1"
        );
        assert_eq!(clone.stage_configs[0].recipe_id, "recipe-1");
        assert_eq!(
            clone.stage_configs[0].scalar_values,
            before[0].stage_configs[0].scalar_values
        );
        assert_eq!(clone.stage_prompts[0].prompt_text, "motion");
        assert_eq!(clone.reference_assets[0].asset_id, "frame");
        assert!(clone.generation_links.is_empty());
        let (instance, revision, key, asset): (String, i64, String, String) = sqlx::query_as(
            "SELECT v.instance_id, v.revision, a.input_key, a.asset_id
             FROM shot_video_input_sets v JOIN shot_video_input_assets a USING (project_id, shot_id, workflow_version_id, recipe_id)
             WHERE v.shot_id = 'sht-copy'",
        ).fetch_one(&pool).await.unwrap();
        assert_ne!(instance, "vin_source");
        assert_eq!(
            (revision, key.as_str(), asset.as_str()),
            (1, "first_frame", "frame")
        );
        let (usage, style): (String, String) = sqlx::query_as(
            "SELECT b.composition_usage, s.prompt_style FROM shot_story_entity_bindings b
             JOIN shots s ON s.id = b.shot_id WHERE s.id = 'sht-copy'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!((usage.as_str(), style.as_str()), ("opening", "cinematic"));
    }

    #[tokio::test]
    async fn composition_read_does_not_wait_for_another_sqlite_writer() {
        use crate::application::ports::StoryEntityRepository;
        use crate::infrastructure::database::repositories::story_entity::SqliteStoryEntityRepository;
        use std::time::Duration;

        let directory = tempdir().unwrap();
        let pool = initialize(&directory.path().join("app.db")).await.unwrap();
        let writer = super::super::begin_immediate(&pool).await.unwrap();
        let repository = SqliteStoryEntityRepository::new(pool.clone());
        let usage = tokio::time::timeout(
            Duration::from_secs(2),
            repository.composition_usage_for_shot("project-1", "sht-1"),
        )
        .await
        .expect("a query should not wait for the writer lock")
        .unwrap();
        assert!(usage.opening_entity_id.is_none());
        writer.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn conditional_delete_preserves_shot_when_an_active_binding_appears() {
        let directory = tempdir().unwrap();
        let pool = initialize(&directory.path().join("app.db")).await.unwrap();
        test_support::seed_task_dependencies(&pool).await;
        let repository = SqliteShotRepository::new(pool.clone());
        repository
            .insert(&shot("sht-delete", "project-1", 0))
            .await
            .unwrap();
        let queue = SqliteProductionQueueRepository::new(pool.clone());
        assert!(!queue
            .has_active_shot_binding("project-1", "sht-delete")
            .await
            .unwrap());
        sqlx::query(
            "INSERT INTO production_batches
             (id, project_id, name, status, continue_on_failure, created_at, updated_at)
             VALUES ('pbt_delete', 'project-1', '删除测试', 'READY', 0, ?, ?)",
        )
        .bind("2026-01-01T00:00:00Z")
        .bind("2026-01-01T00:00:00Z")
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO production_batch_items
             (id, batch_id, ordinal, workflow_version_id, recipe_id, values_json, status, created_at, updated_at)
             VALUES ('pbi_delete', 'pbt_delete', 0, 'workflow-version-1', 'recipe-1', '{}', 'PENDING', ?, ?)",
        )
        .bind("2026-01-01T00:00:00Z").bind("2026-01-01T00:00:00Z")
        .execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO shot_generation_links (id, shot_id, stage, production_batch_item_id, created_at)
             VALUES ('sgl_delete', 'sht-delete', 'image', 'pbi_delete', ?)",
        )
        .bind("2026-01-01T00:00:00Z").execute(&pool).await.unwrap();

        for status in ["PENDING", "DISPATCHING", "DISPATCHED"] {
            sqlx::query("UPDATE production_batch_items SET status = ? WHERE id = 'pbi_delete'")
                .bind(status)
                .execute(&pool)
                .await
                .unwrap();
            assert!(!repository.delete("project-1", "sht-delete").await.unwrap());
            let data = repository
                .find("project-1", "sht-delete")
                .await
                .unwrap()
                .unwrap();
            assert_eq!(data.generation_links.len(), 1);
        }
        sqlx::query(
            "UPDATE production_batch_items SET status = 'SUCCEEDED' WHERE id = 'pbi_delete'",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert!(!repository
            .delete("prj_default", "sht-delete")
            .await
            .unwrap());
        assert!(repository.delete("project-1", "sht-delete").await.unwrap());
        assert!(!repository.delete("project-1", "sht-delete").await.unwrap());
    }

    #[tokio::test]
    async fn shot_repository_validates_media_relations_and_generation_links() {
        let directory = tempdir().unwrap();
        let pool = initialize(&directory.path().join("app.db")).await.unwrap();
        test_support::seed_task_dependencies(&pool).await;
        let repository = SqliteShotRepository::new(pool.clone());
        repository
            .insert(&shot("sht-1", "project-1", 0))
            .await
            .unwrap();
        insert_asset(&pool, "ast-image", "project-1", "image").await;
        insert_asset(&pool, "ast-video", "project-1", "video").await;
        sqlx::query(
            "INSERT INTO tasks (id, project_id, workflow_id, workflow_version_id, recipe_id, status, created_at)
             VALUES ('tsk-1', 'project-1', 'workflow-1', 'workflow-version-1', 'recipe-1', 'SUCCEEDED', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        repository
            .replace_reference_assets(
                "project-1",
                "sht-1",
                ShotStage::Video,
                &["ast-image".to_owned()],
            )
            .await
            .unwrap();
        repository
            .select_image("project-1", "sht-1", "ast-image")
            .await
            .unwrap();
        assert!(repository
            .select_video("project-1", "sht-1", "ast-image")
            .await
            .is_err());
        let link = repository
            .link_generation(
                "project-1",
                "sht-1",
                ShotStage::Image,
                "tsk-1",
                None,
                Utc::now(),
            )
            .await
            .unwrap();
        let data = repository
            .find("project-1", "sht-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(data.generation_links[0].id, link.id);
        assert!(repository
            .replace_reference_assets(
                "project-1",
                "sht-1",
                ShotStage::Image,
                &["ast-video".to_owned()]
            )
            .await
            .is_err());
    }

    #[tokio::test]
    async fn selection_rechecks_current_review_and_exact_source() {
        let directory = tempdir().unwrap();
        let pool = initialize(&directory.path().join("app.db")).await.unwrap();
        test_support::seed_task_dependencies(&pool).await;
        let repo = SqliteShotRepository::new(pool.clone());
        repo.insert(&shot("sht-1", "project-1", 0)).await.unwrap();
        repo.insert(&shot("sht-2", "project-1", 1)).await.unwrap();
        insert_asset(&pool, "ast-video", "project-1", "video").await;
        sqlx::query("INSERT INTO tasks (id, project_id, workflow_id, workflow_version_id, recipe_id, status, created_at)
                     VALUES ('tsk-1', 'project-1', 'workflow-1', 'workflow-version-1', 'recipe-1', 'SUCCEEDED', '2026-01-01T00:00:00Z')")
            .execute(&pool).await.unwrap();
        sqlx::query("UPDATE assets SET source_task_id='tsk-1' WHERE id='ast-video'")
            .execute(&pool)
            .await
            .unwrap();
        repo.link_generation(
            "project-1",
            "sht-1",
            ShotStage::Video,
            "tsk-1",
            None,
            Utc::now(),
        )
        .await
        .unwrap();
        sqlx::query("INSERT INTO artifact_reviews (id, project_id, artifact_id, decision, created_at, updated_at)
                     VALUES ('review-1', 'project-1', 'ast-video', 'PENDING', 't0', 't0')")
            .execute(&pool).await.unwrap();
        assert!(repo
            .select_result_checked("project-1", "sht-2", ShotStage::Video, "ast-video", true)
            .await
            .is_err());
        assert!(repo
            .select_result_checked("project-1", "sht-1", ShotStage::Video, "ast-video", true)
            .await
            .is_ok());
        sqlx::query("UPDATE shots SET selected_video_asset_id=NULL WHERE id='sht-1'")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE artifact_reviews SET decision='REJECTED', revision=1 WHERE id='review-1'",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert!(repo
            .select_result_checked("project-1", "sht-1", ShotStage::Video, "ast-video", true)
            .await
            .is_err());
        assert!(repo
            .select_video("project-1", "sht-1", "ast-video")
            .await
            .is_err());
        assert!(repo
            .find("project-1", "sht-1")
            .await
            .unwrap()
            .unwrap()
            .shot
            .selected_video_asset_id
            .is_none());
    }

    #[tokio::test]
    async fn atomic_bulk_insert_rejects_existing_names_inside_transaction() {
        let directory = tempdir().unwrap();
        let pool = initialize(&directory.path().join("app.db")).await.unwrap();
        test_support::seed_task_dependencies(&pool).await;
        let repository = SqliteShotRepository::new(pool.clone());

        let mut first = shot("sht-1", "project-1", 0);
        first.name = "  Same Name  ".to_owned();
        repository
            .insert_shots_atomic("project-1", &[first], &[])
            .await
            .unwrap();

        let mut duplicate = shot("sht-2", "project-1", 1);
        duplicate.name = "same name".to_owned();
        let error = repository
            .insert_shots_atomic("project-1", &[duplicate], &[])
            .await
            .expect_err("duplicate name should be rejected by the repository transaction");
        assert!(error.to_string().contains("duplicate shot name"));
        assert_eq!(repository.list("project-1").await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn clone_video_shot_preserves_video_inputs_without_stage_config() {
        let directory = tempdir().unwrap();
        let pool = initialize(&directory.path().join("app.db")).await.unwrap();
        test_support::seed_task_dependencies(&pool).await;
        let repository = SqliteShotRepository::new(pool.clone());
        repository
            .insert(&shot("sht-default", "project-1", 0))
            .await
            .unwrap();
        insert_asset(&pool, "frame", "project-1", "image").await;
        for statement in [
            "INSERT INTO shot_video_input_sets VALUES
                ('project-1', 'sht-default', 'workflow-version-1', 'recipe-1', 'vin_default', 2, '2026-01-01T00:00:00Z')",
            "INSERT INTO shot_video_input_assets VALUES
                ('project-1', 'sht-default', 'workflow-version-1', 'recipe-1', 'first_frame', 0, 'frame')",
        ] {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }

        let copied = repository
            .clone_video_after("project-1", "sht-default", "sht-copy", Utc::now())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(copied.ordinal, 1);

        let (instance, revision, key, asset): (String, i64, String, String) = sqlx::query_as(
            "SELECT v.instance_id, v.revision, a.input_key, a.asset_id
             FROM shot_video_input_sets v
             JOIN shot_video_input_assets a
               USING (project_id, shot_id, workflow_version_id, recipe_id)
             WHERE v.project_id = 'project-1' AND v.shot_id = 'sht-copy'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(instance.starts_with("vin_"));
        assert_ne!(instance, "vin_default");
        assert_eq!(
            (revision, key.as_str(), asset.as_str()),
            (1, "first_frame", "frame")
        );
    }
}
