use super::{
    format_datetime, i64_to_u64, map_domain_error, map_sqlx_error, parse_datetime, parse_json,
    serialize_json,
};
use crate::application::ports::{
    AssetRepository, ExternalAssetImportRecord, RepositoryError, TaskOutputAssetMapping,
};
use crate::domain::{
    Asset, AssetId, AssetRelation, AssetRelationId, AssetRelationType, AssetType, AssetVersion,
    AssetVersionId, TaskId,
};
use async_trait::async_trait;
use sqlx::{QueryBuilder, Sqlite, SqlitePool, Transaction};

#[derive(Clone)]
pub struct SqliteAssetRepository {
    pool: SqlitePool,
}

impl SqliteAssetRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl AssetRepository for SqliteAssetRepository {
    async fn insert_external_source(&self, asset: &Asset) -> Result<(), RepositoryError> {
        asset
            .validate()
            .map_err(|error| map_domain_error("source asset validation", error))?;
        if asset.source_task_id.is_some()
            || asset.category != format!("source_{}", asset.asset_type.as_str())
        {
            return Err(RepositoryError::integrity(
                "external source cannot be a generated Asset",
            ));
        }
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;
        insert_asset(&mut tx, asset).await?;
        sqlx::query(
            "INSERT INTO external_asset_imports
             (asset_id, project_id, media_type, sha256, mime_type, file_size, width, height, duration_ms, imported_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(asset.id.as_str()).bind(&asset.project_id).bind(asset.asset_type.as_str())
        .bind(&asset.sha256).bind(&asset.mime_type)
        .bind(i64::try_from(asset.file_size).map_err(|_| RepositoryError::integrity("source size overflow"))?)
        .bind(i64::from(asset.width)).bind(i64::from(asset.height))
        .bind(asset.duration_ms.map(i64::try_from).transpose().map_err(|_| RepositoryError::integrity("source duration overflow"))?)
        .bind(format_datetime(asset.created_at))
        .execute(&mut *tx).await.map_err(map_sqlx_error)?;
        tx.commit().await.map_err(map_sqlx_error)
    }

    async fn list_external_source_hash_matches(
        &self,
        project_id: &str,
        hashes: &[String],
    ) -> Result<Vec<Asset>, RepositoryError> {
        if hashes.is_empty() {
            return Ok(Vec::new());
        }
        let values = serde_json::to_string(hashes).map_err(|error| {
            RepositoryError::serialization("source digest lookup", error.to_string())
        })?;
        let rows = sqlx::query_as::<_, AssetRow>(&format!(
            "{ASSET_SELECT} WHERE project_id=? AND source_task_id IS NULL
             AND category IN ('source_image','source_video','source_audio')
             AND sha256 IN (SELECT value FROM json_each(?))
             ORDER BY sha256,id"
        ))
        .bind(project_id)
        .bind(values)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        rows.into_iter().map(AssetRow::try_into_domain).collect()
    }

    async fn find_external_import(
        &self,
        project_id: &str,
        asset_id: &AssetId,
    ) -> Result<Option<ExternalAssetImportRecord>, RepositoryError> {
        let row = sqlx::query_as::<_, ExternalImportRow>(
            "SELECT asset_id, project_id, media_type, sha256, mime_type, file_size, width, height, duration_ms, imported_at
             FROM external_asset_imports WHERE project_id = ? AND asset_id = ?",
        )
        .bind(project_id).bind(asset_id.as_str())
        .fetch_optional(&self.pool).await.map_err(map_sqlx_error)?;
        row.map(|r| {
            Ok(ExternalAssetImportRecord {
                asset_id: r.asset_id,
                project_id: r.project_id,
                media_type: r.media_type,
                sha256: r.sha256,
                mime_type: r.mime_type,
                file_size: i64_to_u64("external import file_size", r.file_size)?,
                width: u32::try_from(r.width)
                    .map_err(|_| RepositoryError::integrity("invalid import width"))?,
                height: u32::try_from(r.height)
                    .map_err(|_| RepositoryError::integrity("invalid import height"))?,
                duration_ms: r
                    .duration_ms
                    .map(|v| i64_to_u64("external import duration_ms", v))
                    .transpose()?,
                imported_at: parse_datetime("external import imported_at", &r.imported_at)?,
            })
        })
        .transpose()
    }

    async fn insert_many(&self, assets: &[Asset]) -> Result<(), RepositoryError> {
        if assets.is_empty() {
            return Ok(());
        }

        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;
        for asset in assets {
            asset
                .validate()
                .map_err(|error| map_domain_error("asset validation", error))?;
            insert_asset(&mut transaction, asset).await?;
        }
        transaction.commit().await.map_err(map_sqlx_error)?;
        Ok(())
    }

    async fn insert_generated_outputs(
        &self,
        assets: &[Asset],
        mappings: &[TaskOutputAssetMapping],
    ) -> Result<(), RepositoryError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;
        for asset in assets {
            asset
                .validate()
                .map_err(|error| map_domain_error("asset validation", error))?;
            insert_asset(&mut transaction, asset).await?;
            let version = AssetVersion::new(
                AssetVersionId::new(),
                asset.project_id.clone(),
                asset.id.clone(),
                1,
                asset.metadata_json.clone(),
                asset.storage_path.clone(),
                asset.sha256.clone(),
                asset.created_at,
            )
            .map_err(|error| map_domain_error("generated asset version", error))?;
            insert_asset_version(&mut transaction, &version).await?;
        }
        for mapping in mappings {
            sqlx::query(
                "INSERT INTO task_output_assets
                    (task_id, output_id, ordinal, asset_id, created_at)
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(mapping.task_id.as_str())
            .bind(&mapping.output_id)
            .bind(i64::from(mapping.ordinal))
            .bind(mapping.asset_id.as_str())
            .bind(format_datetime(mapping.created_at))
            .execute(&mut *transaction)
            .await
            .map_err(map_sqlx_error)?;
        }
        transaction.commit().await.map_err(map_sqlx_error)?;
        Ok(())
    }

    async fn list_output_mappings(
        &self,
        task_id: &TaskId,
    ) -> Result<Vec<TaskOutputAssetMapping>, RepositoryError> {
        let rows = sqlx::query_as::<_, TaskOutputAssetMappingRow>(
            "SELECT task_id, output_id, ordinal, asset_id, created_at
             FROM task_output_assets
             WHERE task_id = ?
             ORDER BY output_id ASC, ordinal ASC",
        )
        .bind(task_id.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        rows.into_iter()
            .map(TaskOutputAssetMappingRow::try_into_domain)
            .collect()
    }

    async fn list_output_mappings_for_tasks(
        &self,
        task_ids: &[TaskId],
    ) -> Result<Vec<TaskOutputAssetMapping>, RepositoryError> {
        let mut out = Vec::new();
        for chunk in task_ids.chunks(500) {
            let mut query = QueryBuilder::<Sqlite>::new("SELECT task_id, output_id, ordinal, asset_id, created_at FROM task_output_assets WHERE task_id IN (");
            let mut separated = query.separated(", ");
            for id in chunk {
                separated.push_bind(id.as_str());
            }
            separated.push_unseparated(") ORDER BY task_id, output_id, ordinal");
            let rows = query
                .build_query_as::<TaskOutputAssetMappingRow>()
                .fetch_all(&self.pool)
                .await
                .map_err(map_sqlx_error)?;
            for row in rows {
                out.push(row.try_into_domain()?);
            }
        }
        Ok(out)
    }

    async fn run_owns_output(
        &self,
        project_id: &str,
        task_ids: &[TaskId],
        asset_id: &AssetId,
    ) -> Result<bool, RepositoryError> {
        if task_ids.is_empty() {
            return Ok(false);
        }
        let ids = serde_json::json!(task_ids.iter().map(TaskId::as_str).collect::<Vec<_>>());
        let found: i64 = sqlx::query_scalar(
            "WITH owned_tasks AS (
                SELECT id FROM tasks WHERE project_id=?1 AND id IN (SELECT value FROM json_each(?3))
             )
             SELECT EXISTS (
                 SELECT 1 FROM assets a WHERE a.id=?2 AND a.project_id=?1 AND (
                     EXISTS (SELECT 1 FROM task_output_assets m WHERE m.asset_id=a.id
                             AND m.task_id IN (SELECT id FROM owned_tasks))
                     OR (a.source_task_id IN (SELECT id FROM owned_tasks) AND NOT EXISTS (
                         SELECT 1 FROM task_output_assets m JOIN assets mapped ON mapped.id=m.asset_id
                         WHERE m.task_id=a.source_task_id
                     ))
                 )
             )",
        )
        .bind(project_id).bind(asset_id.as_str()).bind(ids.to_string())
        .fetch_one(&self.pool).await.map_err(map_sqlx_error)?;
        Ok(found != 0)
    }

    async fn find_by_id(&self, asset_id: &AssetId) -> Result<Option<Asset>, RepositoryError> {
        let row = sqlx::query_as::<_, AssetRow>(&format!("{ASSET_SELECT} WHERE id = ?"))
            .bind(asset_id.as_str())
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx_error)?;
        row.map(AssetRow::try_into_domain).transpose()
    }

    async fn find_many_by_ids(&self, asset_ids: &[AssetId]) -> Result<Vec<Asset>, RepositoryError> {
        if asset_ids.is_empty() {
            return Ok(Vec::new());
        }

        let mut query = QueryBuilder::<Sqlite>::new(format!("{ASSET_SELECT} WHERE id IN ("));
        let mut separated = query.separated(", ");
        for asset_id in asset_ids {
            separated.push_bind(asset_id.as_str());
        }
        separated.push_unseparated(") ORDER BY id ASC");
        let rows = query
            .build_query_as::<AssetRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_error)?;
        rows.into_iter().map(AssetRow::try_into_domain).collect()
    }

    async fn list_by_source_task(&self, task_id: &TaskId) -> Result<Vec<Asset>, RepositoryError> {
        let rows = sqlx::query_as::<_, AssetRow>(&format!(
            "{ASSET_SELECT} WHERE source_task_id = ? ORDER BY created_at ASC, id ASC"
        ))
        .bind(task_id.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        rows.into_iter().map(AssetRow::try_into_domain).collect()
    }

    async fn list_by_source_tasks(
        &self,
        task_ids: &[TaskId],
    ) -> Result<Vec<Asset>, RepositoryError> {
        if task_ids.is_empty() {
            return Ok(Vec::new());
        }

        let mut query =
            QueryBuilder::<Sqlite>::new(format!("{ASSET_SELECT} WHERE source_task_id IN ("));
        let mut separated = query.separated(", ");
        for task_id in task_ids {
            separated.push_bind(task_id.as_str());
        }
        separated.push_unseparated(") ORDER BY source_task_id ASC, created_at ASC, id ASC");
        let rows = query
            .build_query_as::<AssetRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_error)?;
        rows.into_iter().map(AssetRow::try_into_domain).collect()
    }

    async fn list_recent(
        &self,
        project_id: &str,
        limit: u32,
    ) -> Result<Vec<Asset>, RepositoryError> {
        let rows = sqlx::query_as::<_, AssetRow>(&format!(
            "{ASSET_SELECT} WHERE project_id = ? ORDER BY created_at DESC, id DESC LIMIT ?"
        ))
        .bind(project_id)
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        rows.into_iter().map(AssetRow::try_into_domain).collect()
    }

    async fn insert_asset_version(&self, version: &AssetVersion) -> Result<(), RepositoryError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;
        insert_asset_version(&mut transaction, version).await?;
        transaction.commit().await.map_err(map_sqlx_error)?;
        Ok(())
    }

    async fn find_asset_version_by_id(
        &self,
        project_id: &str,
        version_id: &AssetVersionId,
    ) -> Result<Option<AssetVersion>, RepositoryError> {
        let row = sqlx::query_as::<_, AssetVersionRow>(
            "SELECT id, project_id, asset_id, version_number, metadata_snapshot,
                    location, checksum, created_at
             FROM asset_versions
             WHERE project_id = ? AND id = ?",
        )
        .bind(project_id)
        .bind(version_id.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        row.map(AssetVersionRow::try_into_domain).transpose()
    }

    async fn list_asset_versions(
        &self,
        project_id: &str,
        asset_id: &AssetId,
    ) -> Result<Vec<AssetVersion>, RepositoryError> {
        let rows = sqlx::query_as::<_, AssetVersionRow>(
            "SELECT id, project_id, asset_id, version_number, metadata_snapshot,
                    location, checksum, created_at
             FROM asset_versions
             WHERE project_id = ? AND asset_id = ?
             ORDER BY version_number ASC, id ASC",
        )
        .bind(project_id)
        .bind(asset_id.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        rows.into_iter()
            .map(AssetVersionRow::try_into_domain)
            .collect()
    }

    async fn current_asset_version(
        &self,
        project_id: &str,
        asset_id: &AssetId,
    ) -> Result<Option<AssetVersion>, RepositoryError> {
        let row = sqlx::query_as::<_, AssetVersionRow>(
            "SELECT id, project_id, asset_id, version_number, metadata_snapshot,
                    location, checksum, created_at
             FROM asset_versions
             WHERE project_id = ? AND asset_id = ?
             ORDER BY version_number DESC, id DESC
             LIMIT 1",
        )
        .bind(project_id)
        .bind(asset_id.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        row.map(AssetVersionRow::try_into_domain).transpose()
    }

    async fn insert_asset_relation(&self, relation: &AssetRelation) -> Result<(), RepositoryError> {
        relation
            .validate()
            .map_err(|error| map_domain_error("asset relation validation", error))?;
        let result = sqlx::query(
            "INSERT INTO asset_relations
                (id, project_id, source_asset_id, target_asset_id, relation_type, created_at)
             SELECT ?, ?, ?, ?, ?, ?
             WHERE EXISTS (
                 SELECT 1 FROM assets WHERE id = ? AND project_id = ?
             )
               AND EXISTS (
                 SELECT 1 FROM assets WHERE id = ? AND project_id = ?
             )",
        )
        .bind(relation.id.as_str())
        .bind(&relation.project_id)
        .bind(relation.source_asset_id.as_str())
        .bind(relation.target_asset_id.as_str())
        .bind(relation.relation_type.as_str())
        .bind(format_datetime(relation.created_at))
        .bind(relation.source_asset_id.as_str())
        .bind(&relation.project_id)
        .bind(relation.target_asset_id.as_str())
        .bind(&relation.project_id)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        if result.rows_affected() != 1 {
            return Err(RepositoryError::not_found(
                "asset relation asset",
                relation.source_asset_id.as_str(),
            ));
        }
        Ok(())
    }

    async fn list_asset_relations(
        &self,
        project_id: &str,
        asset_id: &AssetId,
    ) -> Result<Vec<AssetRelation>, RepositoryError> {
        let rows = sqlx::query_as::<_, AssetRelationRow>(
            "SELECT id, project_id, source_asset_id, target_asset_id, relation_type, created_at
             FROM asset_relations
             WHERE project_id = ? AND (source_asset_id = ? OR target_asset_id = ?)
             ORDER BY created_at ASC, id ASC",
        )
        .bind(project_id)
        .bind(asset_id.as_str())
        .bind(asset_id.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        rows.into_iter()
            .map(AssetRelationRow::try_into_domain)
            .collect()
    }

    async fn delete_asset_relation(
        &self,
        project_id: &str,
        relation_id: &AssetRelationId,
    ) -> Result<(), RepositoryError> {
        let result = sqlx::query("DELETE FROM asset_relations WHERE project_id = ? AND id = ?")
            .bind(project_id)
            .bind(relation_id.as_str())
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_error)?;
        if result.rows_affected() != 1 {
            return Err(RepositoryError::not_found(
                "asset relation",
                relation_id.as_str(),
            ));
        }
        Ok(())
    }

    async fn delete_by_ids(
        &self,
        project_id: &str,
        asset_ids: &[AssetId],
    ) -> Result<(), RepositoryError> {
        if asset_ids.is_empty() {
            return Ok(());
        }

        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;
        for asset_id in asset_ids {
            let exists: Option<String> =
                sqlx::query_scalar("SELECT project_id FROM assets WHERE id = ?")
                    .bind(asset_id.as_str())
                    .fetch_optional(&mut *transaction)
                    .await
                    .map_err(map_sqlx_error)?;
            match exists {
                None => {
                    return Err(RepositoryError::not_found("asset", asset_id.as_str()));
                }
                Some(owner) if owner != project_id => {
                    return Err(RepositoryError::integrity(format!(
                        "asset {} does not belong to project {}",
                        asset_id.as_str(),
                        project_id
                    )));
                }
                Some(_) => {}
            }
        }

        if let Some(operation) = crate::application::folder_import_journal::import_write_owner() {
            for asset_id in asset_ids {
                let pristine: i64 = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM folder_import_owned_resources g
                        JOIN folder_batch_import_operations op ON op.id=g.operation_id
                        WHERE g.operation_id=? AND op.project_id=? AND op.status='writing'
                          AND g.resource_kind='asset' AND g.resource_id=? AND g.external_revision=0)",
                )
                .bind(&operation).bind(project_id).bind(asset_id.as_str())
                .fetch_one(&mut *transaction).await.map_err(map_sqlx_error)?;
                if pristine == 0 {
                    return Err(RepositoryError::integrity("导入素材已有后续编辑，已保留。"));
                }
            }
        }

        let references =
            super::asset_deletion::load_references(&mut transaction, project_id, asset_ids).await?;
        for reference in references {
            let reasons = reference.blocking_reasons();
            if !reasons.is_empty() {
                return Err(RepositoryError::AssetDeletionBlocked {
                    asset_id: reference.asset_id.as_str().to_owned(),
                    reasons,
                });
            }
        }

        for asset_id in asset_ids {
            for statement in [
                "DELETE FROM task_output_assets WHERE asset_id = ?",
                "DELETE FROM asset_tag_links WHERE project_id = ? AND asset_id = ?",
                "DELETE FROM asset_favorites WHERE project_id = ? AND asset_id = ?",
                "DELETE FROM asset_video_prompts WHERE project_id = ? AND asset_id = ?",
                "DELETE FROM shot_reference_assets WHERE asset_id = ?",
            ] {
                let result = if statement.contains("project_id = ? AND asset_id = ?") {
                    sqlx::query(statement)
                        .bind(project_id)
                        .bind(asset_id.as_str())
                        .execute(&mut *transaction)
                        .await
                } else {
                    sqlx::query(statement)
                        .bind(asset_id.as_str())
                        .execute(&mut *transaction)
                        .await
                };
                result.map_err(map_sqlx_error)?;
            }
            let memberships: Vec<(String, i64)> = sqlx::query_as(
                "DELETE FROM reference_set_items
                 WHERE asset_id = ? AND reference_set_id IN (
                     SELECT id FROM reference_sets WHERE project_id = ?
                 )
                 RETURNING reference_set_id, ordinal",
            )
            .bind(asset_id.as_str())
            .bind(project_id)
            .fetch_all(&mut *transaction)
            .await
            .map_err(map_sqlx_error)?;
            for (set_id, removed_ordinal) in memberships {
                // Advance in order to avoid unique-slot collisions and keep old backups valid.
                let later_ordinals: Vec<i64> = sqlx::query_scalar(
                    "SELECT ordinal FROM reference_set_items
                     WHERE reference_set_id = ? AND ordinal > ? ORDER BY ordinal",
                )
                .bind(&set_id)
                .bind(removed_ordinal)
                .fetch_all(&mut *transaction)
                .await
                .map_err(map_sqlx_error)?;
                for ordinal in later_ordinals {
                    sqlx::query(
                        "UPDATE reference_set_items SET ordinal = ?
                         WHERE reference_set_id = ? AND ordinal = ?",
                    )
                    .bind(ordinal - 1)
                    .bind(&set_id)
                    .bind(ordinal)
                    .execute(&mut *transaction)
                    .await
                    .map_err(map_sqlx_error)?;
                }
            }
            let result = sqlx::query("DELETE FROM assets WHERE project_id = ? AND id = ?")
                .bind(project_id)
                .bind(asset_id.as_str())
                .execute(&mut *transaction)
                .await
                .map_err(map_sqlx_error)?;
            if result.rows_affected() != 1 {
                return Err(RepositoryError::not_found("asset", asset_id.as_str()));
            }
        }
        transaction.commit().await.map_err(map_sqlx_error)?;
        Ok(())
    }
}

#[derive(sqlx::FromRow)]
struct ExternalImportRow {
    asset_id: String,
    project_id: String,
    media_type: String,
    sha256: String,
    mime_type: String,
    file_size: i64,
    width: i64,
    height: i64,
    duration_ms: Option<i64>,
    imported_at: String,
}

const ASSET_SELECT: &str = "SELECT
    id, project_id, type, category, name, original_name, storage_path,
    thumbnail_path, sha256, mime_type, width, height, duration_ms, file_size,
    source_task_id, metadata_json, created_at, updated_at
    FROM assets";

async fn insert_asset(
    transaction: &mut Transaction<'_, Sqlite>,
    asset: &Asset,
) -> Result<(), RepositoryError> {
    let metadata_json = serialize_json("asset metadata_json", Some(&asset.metadata_json))?
        .ok_or_else(|| RepositoryError::serialization("asset metadata_json", "missing value"))?;
    sqlx::query(
        "INSERT INTO assets (
            id, project_id, type, category, name, original_name, storage_path,
            thumbnail_path, sha256, mime_type, width, height, duration_ms, file_size,
            source_task_id, metadata_json, created_at, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(asset.id.as_str())
    .bind(&asset.project_id)
    .bind(asset.asset_type.as_str())
    .bind(&asset.category)
    .bind(&asset.name)
    .bind(&asset.original_name)
    .bind(&asset.storage_path)
    .bind(&asset.thumbnail_path)
    .bind(&asset.sha256)
    .bind(&asset.mime_type)
    .bind(i64::from(asset.width))
    .bind(i64::from(asset.height))
    .bind(
        asset
            .duration_ms
            .map(|value| {
                i64::try_from(value).map_err(|_| {
                    RepositoryError::integrity("asset duration_ms exceeds SQLite integer range")
                })
            })
            .transpose()?,
    )
    .bind(
        i64::try_from(asset.file_size).map_err(|_| {
            RepositoryError::integrity("asset file_size exceeds SQLite integer range")
        })?,
    )
    .bind(asset.source_task_id.as_ref().map(TaskId::as_str))
    .bind(metadata_json)
    .bind(format_datetime(asset.created_at))
    .bind(format_datetime(asset.updated_at))
    .execute(&mut **transaction)
    .await
    .map_err(map_sqlx_error)?;
    Ok(())
}

async fn insert_asset_version(
    transaction: &mut Transaction<'_, Sqlite>,
    version: &AssetVersion,
) -> Result<(), RepositoryError> {
    version
        .validate()
        .map_err(|error| map_domain_error("asset version validation", error))?;
    let metadata_snapshot = serialize_json(
        "asset version metadata_snapshot",
        Some(&version.metadata_snapshot),
    )?
    .ok_or_else(|| {
        RepositoryError::serialization("asset version metadata_snapshot", "missing value")
    })?;
    let result = sqlx::query(
        "INSERT INTO asset_versions
            (id, project_id, asset_id, version_number, metadata_snapshot,
             location, checksum, created_at)
         SELECT ?, ?, ?, ?, ?, ?, ?, ?
         WHERE EXISTS (
             SELECT 1 FROM assets WHERE id = ? AND project_id = ?
         )",
    )
    .bind(version.id.as_str())
    .bind(&version.project_id)
    .bind(version.asset_id.as_str())
    .bind(i64::from(version.version_number))
    .bind(metadata_snapshot)
    .bind(&version.location)
    .bind(&version.checksum)
    .bind(format_datetime(version.created_at))
    .bind(version.asset_id.as_str())
    .bind(&version.project_id)
    .execute(&mut **transaction)
    .await
    .map_err(map_sqlx_error)?;
    if result.rows_affected() != 1 {
        return Err(RepositoryError::not_found(
            "asset",
            version.asset_id.as_str(),
        ));
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct AssetRow {
    id: String,
    project_id: String,
    r#type: String,
    category: Option<String>,
    name: String,
    original_name: Option<String>,
    storage_path: String,
    thumbnail_path: Option<String>,
    sha256: String,
    mime_type: Option<String>,
    width: Option<i64>,
    height: Option<i64>,
    duration_ms: Option<i64>,
    file_size: Option<i64>,
    source_task_id: Option<String>,
    metadata_json: Option<String>,
    created_at: String,
    updated_at: String,
}

impl AssetRow {
    fn try_into_domain(self) -> Result<Asset, RepositoryError> {
        let width = self
            .width
            .map(|value| {
                u32::try_from(value).map_err(|_| {
                    RepositoryError::serialization("asset width", format!("invalid value {value}"))
                })
            })
            .transpose()?
            .unwrap_or_default();
        let height = self
            .height
            .map(|value| {
                u32::try_from(value).map_err(|_| {
                    RepositoryError::serialization("asset height", format!("invalid value {value}"))
                })
            })
            .transpose()?
            .unwrap_or_default();
        let file_size = self.file_size.ok_or_else(|| {
            RepositoryError::serialization("asset file_size", "missing file size")
        })?;
        let source_task_id = self
            .source_task_id
            .map(|value| {
                TaskId::parse(value)
                    .map_err(|error| map_domain_error("asset source_task_id", error))
            })
            .transpose()?;
        let metadata_json = parse_json("asset metadata_json", self.metadata_json.as_deref())?
            .ok_or_else(|| {
                RepositoryError::serialization("asset metadata_json", "missing value")
            })?;
        let asset = Asset {
            id: AssetId::parse(self.id).map_err(|error| map_domain_error("asset id", error))?,
            project_id: self.project_id,
            asset_type: AssetType::try_from_db(&self.r#type)
                .map_err(|error| map_domain_error("asset type", error))?,
            category: self.category.ok_or_else(|| {
                RepositoryError::serialization("asset category", "missing category")
            })?,
            name: self.name,
            original_name: self.original_name.ok_or_else(|| {
                RepositoryError::serialization("asset original_name", "missing original name")
            })?,
            storage_path: self.storage_path,
            thumbnail_path: self.thumbnail_path,
            sha256: self.sha256,
            mime_type: self.mime_type.ok_or_else(|| {
                RepositoryError::serialization("asset mime_type", "missing MIME type")
            })?,
            width,
            height,
            duration_ms: self
                .duration_ms
                .map(|value| i64_to_u64("asset duration_ms", value))
                .transpose()?,
            file_size: i64_to_u64("asset file_size", file_size)?,
            source_task_id,
            metadata_json,
            created_at: parse_datetime("asset created_at", &self.created_at)?,
            updated_at: parse_datetime("asset updated_at", &self.updated_at)?,
        };
        asset
            .validate()
            .map_err(|error| map_domain_error("asset integrity", error))?;
        Ok(asset)
    }
}

#[derive(sqlx::FromRow)]
struct AssetVersionRow {
    id: String,
    project_id: String,
    asset_id: String,
    version_number: i64,
    metadata_snapshot: String,
    location: String,
    checksum: String,
    created_at: String,
}

impl AssetVersionRow {
    fn try_into_domain(self) -> Result<AssetVersion, RepositoryError> {
        let metadata_snapshot = parse_json(
            "asset_versions metadata_snapshot",
            Some(&self.metadata_snapshot),
        )?
        .ok_or_else(|| {
            RepositoryError::serialization("asset_versions metadata_snapshot", "missing value")
        })?;
        let version = AssetVersion::new(
            AssetVersionId::parse_persisted(self.id)
                .map_err(|error| map_domain_error("asset_versions id", error))?,
            self.project_id,
            AssetId::parse(self.asset_id)
                .map_err(|error| map_domain_error("asset_versions asset_id", error))?,
            u32::try_from(self.version_number).map_err(|_| {
                RepositoryError::serialization(
                    "asset_versions version_number",
                    format!("invalid value {}", self.version_number),
                )
            })?,
            metadata_snapshot,
            self.location,
            self.checksum,
            parse_datetime("asset_versions created_at", &self.created_at)?,
        )
        .map_err(|error| map_domain_error("asset_versions integrity", error))?;
        Ok(version)
    }
}

#[derive(sqlx::FromRow)]
struct AssetRelationRow {
    id: String,
    project_id: String,
    source_asset_id: String,
    target_asset_id: String,
    relation_type: String,
    created_at: String,
}

impl AssetRelationRow {
    fn try_into_domain(self) -> Result<AssetRelation, RepositoryError> {
        AssetRelation::new(
            AssetRelationId::parse(self.id)
                .map_err(|error| map_domain_error("asset_relations id", error))?,
            self.project_id,
            AssetId::parse(self.source_asset_id)
                .map_err(|error| map_domain_error("asset_relations source_asset_id", error))?,
            AssetId::parse(self.target_asset_id)
                .map_err(|error| map_domain_error("asset_relations target_asset_id", error))?,
            AssetRelationType::try_from_db(&self.relation_type)
                .map_err(|error| map_domain_error("asset_relations relation_type", error))?,
            parse_datetime("asset_relations created_at", &self.created_at)?,
        )
        .map_err(|error| map_domain_error("asset_relations integrity", error))
    }
}

#[derive(sqlx::FromRow)]
struct TaskOutputAssetMappingRow {
    task_id: String,
    output_id: String,
    ordinal: i64,
    asset_id: String,
    created_at: String,
}

impl TaskOutputAssetMappingRow {
    fn try_into_domain(self) -> Result<TaskOutputAssetMapping, RepositoryError> {
        Ok(TaskOutputAssetMapping {
            task_id: TaskId::parse(self.task_id)
                .map_err(|error| map_domain_error("task_output_assets task_id", error))?,
            output_id: self.output_id,
            ordinal: u32::try_from(self.ordinal).map_err(|_| {
                RepositoryError::serialization(
                    "task_output_assets ordinal",
                    format!("invalid value {}", self.ordinal),
                )
            })?,
            asset_id: AssetId::parse(self.asset_id)
                .map_err(|error| map_domain_error("task_output_assets asset_id", error))?,
            created_at: parse_datetime("task_output_assets created_at", &self.created_at)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::SqliteAssetRepository;
    use crate::application::ports::{
        AssetRepository, RepositoryError, TaskOutputAssetMapping, TaskRepository,
    };
    use crate::domain::{Asset, AssetId, Task, TaskId};
    use crate::infrastructure::database::{
        initialize,
        repositories::{test_support, SqliteTaskRepository},
    };
    use chrono::{TimeZone, Utc};
    use serde_json::json;
    use sqlx::SqlitePool;
    use tempfile::{tempdir, TempDir};

    async fn setup() -> (TempDir, SqlitePool, Task, SqliteAssetRepository) {
        let directory = tempdir().expect("temporary directory");
        let pool = initialize(&directory.path().join("app.db"))
            .await
            .expect("database should initialize");
        test_support::seed_task_dependencies(&pool).await;
        let task = Task::new(
            "project-1",
            "workflow-1",
            "workflow-version-1",
            "recipe-1",
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
        );
        SqliteTaskRepository::new(pool.clone())
            .create(&task, &task.created_event())
            .await
            .expect("task fixture");
        (
            directory,
            pool.clone(),
            task,
            SqliteAssetRepository::new(pool),
        )
    }

    fn asset(task_id: &TaskId, id: &str) -> Asset {
        Asset::new_image(
            AssetId::parse(id).unwrap(),
            "project-1",
            "image",
            "ComfyUI_00001.png",
            format!("C:/project/assets/generated/image/{id}.png"),
            "a".repeat(64),
            "image/png",
            1,
            1,
            67,
            task_id.clone(),
            json!({"position": 0}),
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 1).unwrap(),
        )
        .unwrap()
    }

    fn source_asset(id: &str) -> Asset {
        Asset::new_source_image(
            AssetId::parse(id).unwrap(),
            "project-1",
            "reference.png",
            "reference.png",
            "C:/project/assets/source/image/reference.png",
            "b".repeat(64),
            "image/png",
            2,
            3,
            67,
            json!({"source": "native_import"}),
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 2).unwrap(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn insert_many_round_trips_and_lists_by_task() {
        let (_directory, _pool, task, repository) = setup().await;
        let first = asset(&task.id, "ast_one");
        let second = asset(&task.id, "ast_two");
        repository
            .insert_many(&[first.clone(), second.clone()])
            .await
            .unwrap();
        assert_eq!(repository.find_by_id(&first.id).await.unwrap(), Some(first));
        assert_eq!(
            repository
                .list_by_source_task(&task.id)
                .await
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            repository.list_recent("project-1", 1).await.unwrap().len(),
            1
        );
    }

    #[tokio::test]
    async fn insert_many_is_one_transaction() {
        let (_directory, _pool, task, repository) = setup().await;
        let first = asset(&task.id, "ast_one");
        let duplicate = asset(&task.id, "ast_one");
        assert!(repository.insert_many(&[first, duplicate]).await.is_err());
        assert!(repository
            .find_by_id(&AssetId::parse("ast_one").unwrap())
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn source_asset_round_trips_with_null_source_task() {
        let (_directory, _pool, _task, repository) = setup().await;
        let source = source_asset("ast_source_one");
        repository
            .insert_many(std::slice::from_ref(&source))
            .await
            .unwrap();
        let loaded = repository
            .find_by_id(&source.id)
            .await
            .unwrap()
            .expect("source asset should load");
        assert_eq!(loaded, source);
        assert!(loaded.source_task_id.is_none());

        let source_video = Asset::new_source_video(
            AssetId::parse("ast_source_video").unwrap(),
            "project-1",
            "reference.mp4",
            "reference.mp4",
            "C:/project/assets/source/video/ast_source_video.mp4",
            "c".repeat(64),
            "video/mp4",
            Some(1280),
            Some(720),
            Some(1500),
            1024,
            json!({"source": "native_import"}),
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 3).unwrap(),
        )
        .unwrap();
        let source_audio = Asset::new_source_audio(
            AssetId::parse("ast_source_audio").unwrap(),
            "project-1",
            "reference.wav",
            "reference.wav",
            "C:/project/assets/source/audio/ast_source_audio.wav",
            "d".repeat(64),
            "audio/wav",
            Some(1500),
            1024,
            json!({"source": "native_import"}),
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 4).unwrap(),
        )
        .unwrap();
        repository
            .insert_many(&[source_video.clone(), source_audio.clone()])
            .await
            .unwrap();
        assert_eq!(
            repository.find_by_id(&source_video.id).await.unwrap(),
            Some(source_video)
        );
        assert_eq!(
            repository.find_by_id(&source_audio.id).await.unwrap(),
            Some(source_audio)
        );
    }

    #[tokio::test]
    async fn targeted_review_scope_prefers_mapped_results_and_preserves_legacy_outputs() {
        let (_directory, _pool, task, repo) = setup().await;
        let target = asset(&task.id, "ast_scope_target");
        let other = asset(&task.id, "ast_scope_other");
        let ids = std::slice::from_ref(&task.id);
        repo.insert_many(std::slice::from_ref(&target))
            .await
            .unwrap();
        assert!(repo
            .run_owns_output("project-1", ids, &target.id)
            .await
            .unwrap());
        let mapping = TaskOutputAssetMapping {
            task_id: task.id.clone(),
            output_id: "mapped".into(),
            ordinal: 0,
            asset_id: other.id.clone(),
            created_at: other.created_at,
        };
        repo.insert_generated_outputs(&[other.clone()], &[mapping])
            .await
            .unwrap();
        // Legacy fallback is only used when the source task has no existing mappings.
        assert!(!repo
            .run_owns_output("project-1", ids, &target.id)
            .await
            .unwrap());
        assert!(repo
            .run_owns_output("project-1", ids, &other.id)
            .await
            .unwrap());
        assert!(!repo
            .run_owns_output("another-project", ids, &other.id)
            .await
            .unwrap());
        assert!(!repo
            .run_owns_output("project-1", &[TaskId::new()], &other.id)
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn generated_video_and_output_mapping_round_trip_atomically() {
        let (_directory, _pool, task, repository) = setup().await;
        let video = Asset::new_generated_video(
            AssetId::parse("ast_video_one").unwrap(),
            "project-1",
            "Generated Video 1",
            "ComfyUI_00001.mp4",
            "C:/project/assets/generated/video/ast_video_one.mp4",
            "c".repeat(64),
            "video/mp4",
            Some(1280),
            Some(720),
            Some(1500),
            1024,
            task.id.clone(),
            json!({"mediaKind": "video"}),
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 3).unwrap(),
        )
        .unwrap();
        let mapping = TaskOutputAssetMapping {
            task_id: task.id.clone(),
            output_id: "generated_video".to_owned(),
            ordinal: 0,
            asset_id: video.id.clone(),
            created_at: video.created_at,
        };
        repository
            .insert_generated_outputs(std::slice::from_ref(&video), std::slice::from_ref(&mapping))
            .await
            .unwrap();
        assert_eq!(
            repository.find_by_id(&video.id).await.unwrap(),
            Some(video.clone())
        );
        assert_eq!(
            repository.list_output_mappings(&task.id).await.unwrap(),
            vec![mapping.clone()]
        );
        assert_eq!(
            repository.list_mapped_assets(&task.id).await.unwrap(),
            vec![(mapping, video)]
        );
        let versions = repository
            .list_asset_versions("project-1", &AssetId::parse("ast_video_one").unwrap())
            .await
            .unwrap();
        assert_eq!(versions.len(), 1);
        assert_eq!(versions[0].version_number, 1);
        assert_eq!(
            versions[0].location,
            "C:/project/assets/generated/video/ast_video_one.mp4"
        );
        assert_eq!(versions[0].checksum, "c".repeat(64));
    }

    #[tokio::test]
    async fn mapping_conflict_rolls_back_asset_and_mapping_together() {
        let (_directory, _pool, task, repository) = setup().await;
        let first = Asset::new_generated_video(
            AssetId::parse("ast_video_one").unwrap(),
            "project-1",
            "Generated Video 1",
            "one.mp4",
            "C:/project/assets/generated/video/ast_video_one.mp4",
            "c".repeat(64),
            "video/mp4",
            None,
            None,
            None,
            1024,
            task.id.clone(),
            json!({}),
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 3).unwrap(),
        )
        .unwrap();
        let first_mapping = TaskOutputAssetMapping {
            task_id: task.id.clone(),
            output_id: "generated_video".to_owned(),
            ordinal: 0,
            asset_id: first.id.clone(),
            created_at: first.created_at,
        };
        repository
            .insert_generated_outputs(
                std::slice::from_ref(&first),
                std::slice::from_ref(&first_mapping),
            )
            .await
            .unwrap();
        let second = Asset::new_generated_video(
            AssetId::parse("ast_video_two").unwrap(),
            "project-1",
            "Generated Video 2",
            "two.mp4",
            "C:/project/assets/generated/video/ast_video_two.mp4",
            "d".repeat(64),
            "video/mp4",
            None,
            None,
            None,
            1024,
            task.id.clone(),
            json!({}),
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 4).unwrap(),
        )
        .unwrap();
        let conflict = TaskOutputAssetMapping {
            task_id: task.id.clone(),
            output_id: "generated_video".to_owned(),
            ordinal: 0,
            asset_id: second.id.clone(),
            created_at: second.created_at,
        };
        assert!(repository
            .insert_generated_outputs(
                std::slice::from_ref(&second),
                std::slice::from_ref(&conflict)
            )
            .await
            .is_err());
        assert!(repository.find_by_id(&second.id).await.unwrap().is_none());
        assert_eq!(
            repository
                .list_output_mappings(&task.id)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn delete_removes_asset_relations_but_preserves_task_history() {
        let (_directory, _pool, task, repository) = setup().await;
        let image = asset(&task.id, "ast_delete_me");
        let mapping = TaskOutputAssetMapping {
            task_id: task.id.clone(),
            output_id: "image".to_owned(),
            ordinal: 0,
            asset_id: image.id.clone(),
            created_at: image.created_at,
        };
        repository
            .insert_generated_outputs(std::slice::from_ref(&image), std::slice::from_ref(&mapping))
            .await
            .expect("asset and mapping should insert");

        let error = repository
            .delete_by_ids("project-1", std::slice::from_ref(&image.id))
            .await
            .expect_err("an active source task still protects its output");
        assert!(matches!(
            error,
            RepositoryError::AssetDeletionBlocked { .. }
        ));
        sqlx::query("UPDATE tasks SET status = 'SUCCEEDED', queued_at = created_at, started_at = created_at, finished_at = created_at WHERE id = ?")
            .bind(task.id.as_str()).execute(&_pool).await.unwrap();
        // Schema038 creates only an automatic placeholder; it is not audit history.
        repository
            .delete_by_ids("project-1", std::slice::from_ref(&image.id))
            .await
            .expect("placeholder-only output should delete transactionally");
        assert!(repository.find_by_id(&image.id).await.unwrap().is_none());
        assert!(repository
            .list_output_mappings(&task.id)
            .await
            .unwrap()
            .is_empty());
        let task_repository = SqliteTaskRepository::new(_pool.clone());
        assert!(task_repository
            .find_by_id(&task.id)
            .await
            .expect("task should remain queryable")
            .is_some());
        assert_eq!(
            task_repository.list_events(&task.id).await.unwrap().len(),
            1
        );
    }

    #[tokio::test]
    async fn delete_cleans_organization_prompt_and_legacy_shot_relations() {
        let (_directory, pool, task, repository) = setup().await;
        let image = asset(&task.id, "ast_delete_relations");
        repository
            .insert_many(std::slice::from_ref(&image))
            .await
            .expect("asset should insert");
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO asset_tags
             (id, project_id, name, normalized_name, created_at, updated_at)
             VALUES ('tag_delete_test', 'project-1', 'Delete', 'delete', ?, ?)",
        )
        .bind(&now)
        .bind(&now)
        .execute(&pool)
        .await
        .expect("tag fixture");
        sqlx::query(
            "INSERT INTO asset_tag_links (asset_id, tag_id, project_id, created_at)
             VALUES (?, 'tag_delete_test', 'project-1', ?)",
        )
        .bind(image.id.as_str())
        .bind(&now)
        .execute(&pool)
        .await
        .expect("tag link fixture");
        sqlx::query(
            "INSERT INTO asset_favorites (asset_id, project_id, created_at)
             VALUES (?, 'project-1', ?)",
        )
        .bind(image.id.as_str())
        .bind(&now)
        .execute(&pool)
        .await
        .expect("favorite fixture");
        sqlx::query(
            "INSERT INTO asset_video_prompts (asset_id, project_id, prompt_text, updated_at)
             VALUES (?, 'project-1', 'move gently', ?)",
        )
        .bind(image.id.as_str())
        .bind(&now)
        .execute(&pool)
        .await
        .expect("video prompt fixture");
        sqlx::query(
            "INSERT INTO shots
             (id, project_id, ordinal, name, prompt_text, prompt_entry_id, prompt_version_id,
              selected_image_asset_id, selected_video_asset_id, created_at, updated_at)
             VALUES ('shot_delete_test', 'project-1', 0, 'Shot', 'Prompt', NULL, NULL, NULL, NULL, ?, ?)",
        )
        .bind(&now)
        .bind(&now)
        .execute(&pool)
        .await
        .expect("shot fixture");
        sqlx::query(
            "INSERT INTO shot_reference_assets (shot_id, stage, asset_id, ordinal)
             VALUES ('shot_delete_test', 'image', ?, 0)",
        )
        .bind(image.id.as_str())
        .execute(&pool)
        .await
        .expect("shot reference fixture");
        sqlx::query(
            "INSERT INTO generation_snapshots
             (id, task_id, workflow_json, recipe_yaml, user_inputs_json, resolved_inputs_json, created_at)
             VALUES ('snapshot_delete_test', ?, '{}', 'schema_version: 1', '{}', '{}', ?)",
        )
        .bind(task.id.as_str())
        .bind(&now)
        .execute(&pool)
        .await
        .expect("snapshot fixture");

        let blocked = repository
            .delete_by_ids("project-1", std::slice::from_ref(&image.id))
            .await
            .expect_err("shot references must protect the asset inside the transaction");
        assert!(
            matches!(blocked, RepositoryError::AssetDeletionBlocked { reasons, .. }
            if reasons.iter().any(|reason| reason.contains("shot_delete_test")))
        );
        sqlx::query("DELETE FROM shot_reference_assets WHERE shot_id = 'shot_delete_test'")
            .execute(&pool)
            .await
            .expect("explicitly unbind the shot reference");
        sqlx::query("UPDATE tasks SET status = 'SUCCEEDED', queued_at = created_at, started_at = created_at, finished_at = created_at WHERE id = ?")
            .bind(task.id.as_str()).execute(&pool).await.unwrap();
        repository
            .delete_by_ids("project-1", std::slice::from_ref(&image.id))
            .await
            .expect("unprotected asset relations should delete");
        let relation_count: i64 = sqlx::query_scalar(
            "SELECT
                (SELECT COUNT(*) FROM asset_tag_links WHERE asset_id = ?)
              + (SELECT COUNT(*) FROM asset_favorites WHERE asset_id = ?)
              + (SELECT COUNT(*) FROM asset_video_prompts WHERE asset_id = ?)
              + (SELECT COUNT(*) FROM shot_reference_assets WHERE asset_id = ?)",
        )
        .bind(image.id.as_str())
        .bind(image.id.as_str())
        .bind(image.id.as_str())
        .bind(image.id.as_str())
        .fetch_one(&pool)
        .await
        .expect("relation count");
        assert_eq!(relation_count, 0);
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM generation_snapshots WHERE task_id = ?",
            )
            .bind(task.id.as_str())
            .fetch_one(&pool)
            .await
            .expect("snapshot count"),
            1
        );
        assert!(SqliteTaskRepository::new(pool)
            .find_by_id(&task.id)
            .await
            .expect("task should remain")
            .is_some());
    }

    #[tokio::test]
    async fn deleting_asset_cascades_v2_rows_and_preserves_unrelated_records() {
        let (_directory, pool, task, repository) = setup().await;
        let source = source_asset("ast_v2_cascade_source");
        let target = source_asset("ast_v2_cascade_target");
        repository
            .insert_many(&[source.clone(), target.clone()])
            .await
            .expect("assets should insert");
        let now = "2026-01-01T00:00:02Z";
        sqlx::query(
            "INSERT INTO asset_versions
             (id, project_id, asset_id, version_number, metadata_snapshot, location, checksum, created_at)
             VALUES ('av_v2_cascade', 'project-1', ?, 1, '{}', 'C:/project/v1.png', ?, ?)",
        )
        .bind(source.id.as_str())
        .bind("c".repeat(64))
        .bind(now)
        .execute(&pool)
        .await
        .expect("version fixture should insert");
        sqlx::query(
            "INSERT INTO asset_relations
             (id, project_id, source_asset_id, target_asset_id, relation_type, created_at)
             VALUES ('rel_v2_cascade', 'project-1', ?, ?, 'DERIVED_FROM', ?)",
        )
        .bind(source.id.as_str())
        .bind(target.id.as_str())
        .bind(now)
        .execute(&pool)
        .await
        .expect("relation fixture should insert");

        repository
            .delete_by_ids("project-1", std::slice::from_ref(&source.id))
            .await
            .expect("asset should delete with v2 rows");

        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM asset_versions WHERE asset_id = ?",)
                .bind(source.id.as_str())
                .fetch_one(&pool)
                .await
                .expect("version count"),
            0
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM asset_relations
                 WHERE source_asset_id = ? OR target_asset_id = ?",
            )
            .bind(source.id.as_str())
            .bind(source.id.as_str())
            .fetch_one(&pool)
            .await
            .expect("relation count"),
            0
        );
        assert!(repository
            .find_by_id(&target.id)
            .await
            .expect("unrelated asset should remain")
            .is_some());
        assert!(SqliteTaskRepository::new(pool)
            .find_by_id(&task.id)
            .await
            .expect("task history should remain")
            .is_some());
    }
}
