use super::map_sqlx_error;
use crate::application::{
    folder_import_journal::{
        import_write_owner, FolderImportJournal, ImportRecoveryResource, ImportReservation,
        OwnedImportResource, UnfinishedFolderImport,
    },
    ports::RepositoryError,
};
use sqlx::{SqliteConnection, SqlitePool};

pub(crate) struct SqliteFolderImportJournal(pub SqlitePool);

/// Set and clear inside the caller's business transaction. Other SQLite
/// writers never see this uncommitted marker. Rollback drops it automatically.
pub(super) async fn enter_author(tx: &mut SqliteConnection) -> Result<bool, RepositoryError> {
    let Some(operation) = import_write_owner() else {
        return Ok(false);
    };
    sqlx::query("INSERT INTO folder_import_write_scope (slot, operation_id) VALUES (1, ?)")
        .bind(operation)
        .execute(tx)
        .await
        .map_err(map_sqlx_error)?;
    Ok(true)
}
pub(super) async fn leave_author(
    tx: &mut SqliteConnection,
    entered: bool,
) -> Result<(), RepositoryError> {
    if entered {
        sqlx::query("DELETE FROM folder_import_write_scope WHERE slot = 1")
            .execute(tx)
            .await
            .map_err(map_sqlx_error)?;
    }
    Ok(())
}

fn verify_changed(changed: u64) -> Result<(), RepositoryError> {
    if changed == 1 {
        Ok(())
    } else {
        Err(RepositoryError::integrity(
            "folder import operation not found or changed",
        ))
    }
}

async fn owned_items(
    conn: &mut SqliteConnection,
    project: &str,
    table: &str,
    ids: Vec<String>,
) -> Result<Vec<ImportRecoveryResource>, RepositoryError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    // The four table names are fixed by this adapter; the IDs are parameters.
    let stmt = format!(
        "SELECT id, name FROM {table} WHERE project_id = ?
                        AND id IN (SELECT value FROM json_each(?)) ORDER BY name, id"
    );
    let rows = sqlx::query_as::<_, (String, String)>(&stmt)
        .bind(project)
        .bind(serde_json::json!(ids).to_string())
        .fetch_all(conn)
        .await
        .map_err(map_sqlx_error)?;
    Ok(rows
        .into_iter()
        .map(|(id, name)| ImportRecoveryResource { id, name })
        .collect())
}

#[async_trait::async_trait]
impl FolderImportJournal for SqliteFolderImportJournal {
    async fn begin(
        &self,
        project: &str,
        id: &str,
        manifest: &str,
        selection: &str,
        reserved: &ImportReservation,
    ) -> Result<(), RepositoryError> {
        let json = serde_json::to_string(reserved)
            .map_err(|e| RepositoryError::integrity(e.to_string()))?;
        let mut tx = self
            .0
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;
        let result = sqlx::query(
            "INSERT INTO folder_batch_import_operations
               (id, project_id, manifest_sha256, selection_sha256, reservations_json)
             SELECT ?, ?, ?, ?, ?
             WHERE NOT EXISTS (
               SELECT 1 FROM folder_batch_import_operations
               WHERE project_id=? AND manifest_sha256=? AND source='folder' AND status IN ('writing','partial')
             )",
        )
        .bind(id)
        .bind(project)
        .bind(manifest)
        .bind(selection)
        .bind(json)
        .bind(project)
        .bind(manifest)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        verify_changed(result.rows_affected())?;
        for (kind, ids) in [
            ("shot", serde_json::json!(reserved.shots)),
            (
                "entity",
                serde_json::json!(reserved.entities.values().collect::<Vec<_>>()),
            ),
            (
                "asset",
                serde_json::json!(reserved.assets.values().collect::<Vec<_>>()),
            ),
        ] {
            sqlx::query("INSERT INTO folder_import_owned_resources(operation_id, resource_kind, resource_id)
                         SELECT ?, ?, value FROM json_each(?)")
                .bind(id).bind(kind).bind(ids.to_string())
                .execute(&mut *tx).await.map_err(map_sqlx_error)?;
        }
        tx.commit().await.map_err(map_sqlx_error)
    }

    async fn delete_pristine(
        &self,
        project: &str,
        operation: &str,
        kind: OwnedImportResource,
        id: &str,
    ) -> Result<bool, RepositoryError> {
        let statement = match kind {
            OwnedImportResource::Shot => "DELETE FROM shots WHERE project_id=? AND id=? AND
                EXISTS (SELECT 1 FROM folder_import_owned_resources g JOIN folder_batch_import_operations op
                        ON op.id=g.operation_id WHERE g.operation_id=? AND op.project_id=shots.project_id
                        AND op.source='folder' AND op.status='writing' AND g.resource_id=shots.id AND g.resource_kind='shot' AND g.external_revision=0)
                AND NOT EXISTS (SELECT 1 FROM shot_generation_links l WHERE l.shot_id=shots.id
                                AND (l.task_id IS NOT NULL OR l.production_batch_item_id IS NOT NULL))",
            OwnedImportResource::Entity => "DELETE FROM story_entities WHERE project_id=? AND id=? AND
                EXISTS (SELECT 1 FROM folder_import_owned_resources g JOIN folder_batch_import_operations op
                        ON op.id=g.operation_id WHERE g.operation_id=? AND op.project_id=story_entities.project_id
                        AND op.source='folder' AND op.status='writing' AND g.resource_id=story_entities.id AND g.resource_kind='entity' AND g.external_revision=0)
                AND NOT EXISTS (SELECT 1 FROM shot_story_entity_bindings b
                                WHERE b.entity_id=story_entities.id AND b.project_id=story_entities.project_id)",
        };
        let result = sqlx::query(statement)
            .bind(project)
            .bind(id)
            .bind(operation)
            .execute(&self.0)
            .await
            .map_err(map_sqlx_error)?;
        Ok(result.rows_affected() == 1)
    }

    async fn advance(&self, project: &str, id: &str, stage: &str) -> Result<(), RepositoryError> {
        let result = sqlx::query(
            "UPDATE folder_batch_import_operations SET stage=? WHERE project_id=? AND id=? AND source='folder' AND status='writing'")
            .bind(stage).bind(project).bind(id).execute(&self.0).await.map_err(map_sqlx_error)?;
        verify_changed(result.rows_affected())
    }

    async fn finish(
        &self,
        project: &str,
        id: &str,
        outcome: &str,
        receipt: &str,
    ) -> Result<(), RepositoryError> {
        let mut tx = self.0.begin().await.map_err(map_sqlx_error)?;
        let result = sqlx::query(
            "UPDATE folder_batch_import_operations SET status=?, receipt_json=?
             WHERE project_id=? AND id=? AND source='folder' AND (status='writing' OR status=? AND status='completed')",
        )
        .bind(outcome)
        .bind(receipt)
        .bind(project)
        .bind(id)
        .bind(outcome)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        verify_changed(result.rows_affected())?;
        sqlx::query("DELETE FROM folder_import_owned_resources WHERE operation_id=?")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_error)?;
        tx.commit().await.map_err(map_sqlx_error)
    }

    async fn unfinished(
        &self,
        project: &str,
        after_id: Option<&str>,
        manifest: Option<&str>,
    ) -> Result<Vec<UnfinishedFolderImport>, RepositoryError> {
        let mut tx = self.0.begin().await.map_err(map_sqlx_error)?;
        let rows = sqlx::query_as::<_, (String, String, String, String, String)>(
            "WITH cursor AS (
                 SELECT CASE WHEN manifest_sha256=?1 THEN 1 ELSE 0 END AS priority, created_at, id
                 FROM folder_batch_import_operations WHERE project_id=?2 AND id=?3 AND source='folder'
             )
             SELECT op.id, op.manifest_sha256, op.stage, op.status, op.reservations_json
             FROM folder_batch_import_operations op
             WHERE op.source='folder' AND op.project_id=?2 AND op.status IN ('writing','partial')
               AND (?3 IS NULL OR
                 (CASE WHEN op.manifest_sha256=?1 THEN 1 ELSE 0 END, op.created_at, op.id)
                   < (SELECT priority, created_at, id FROM cursor))
             ORDER BY CASE WHEN op.manifest_sha256=?1 THEN 1 ELSE 0 END DESC,
                      op.created_at DESC, op.id DESC LIMIT 20",
        )
        .bind(manifest)
        .bind(project)
        .bind(after_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        let mut operations = Vec::with_capacity(rows.len());
        for (id, manifest_sha256, stage, status, json) in rows {
            let plan: ImportReservation = serde_json::from_str(&json)
                .map_err(|e| RepositoryError::integrity(e.to_string()))?;
            let unverified_files = !plan.assets.is_empty();
            operations.push(UnfinishedFolderImport {
                id,
                manifest_sha256,
                stage,
                status,
                unverified_files,
                shots: owned_items(&mut tx, project, "shots", plan.shots).await?,
                entities: owned_items(
                    &mut tx,
                    project,
                    "story_entities",
                    plan.entities.into_values().collect(),
                )
                .await?,
                assets: owned_items(
                    &mut tx,
                    project,
                    "assets",
                    plan.assets.into_values().collect(),
                )
                .await?,
                batch: owned_items(
                    &mut tx,
                    project,
                    "production_batches",
                    plan.batch_id.into_iter().collect(),
                )
                .await?
                .into_iter()
                .next(),
            });
        }
        tx.commit().await.map_err(map_sqlx_error)?;
        Ok(operations)
    }

    async fn acknowledge(&self, project: &str, id: &str) -> Result<(), RepositoryError> {
        let mut tx = self.0.begin().await.map_err(map_sqlx_error)?;
        let result = sqlx::query(
            "UPDATE folder_batch_import_operations SET status='reviewed'
             WHERE project_id=? AND id=? AND source='folder' AND status IN ('writing','partial')",
        )
        .bind(project)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        verify_changed(result.rows_affected())?;
        sqlx::query("DELETE FROM folder_import_owned_resources WHERE operation_id=?")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_error)?;
        tx.commit().await.map_err(map_sqlx_error)
    }
}
