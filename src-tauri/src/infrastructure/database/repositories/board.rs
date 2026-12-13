use super::{begin_immediate, format_datetime, map_sqlx_error};
use crate::{
    application::{
        ports::{RepositoryError, ShotStagePromptRecord, ShotVideoInputScope},
        product::creation_facade::{
            BoardReceipt, BoardReceiptPage, BoardRepository, BoardWriteError, PreparedBoard,
        },
    },
    domain::ShotStage,
};
use sqlx::{FromRow, Sqlite, SqlitePool, Transaction};
use std::collections::{BTreeMap, HashSet};

pub struct SqliteBoardRepository {
    pool: SqlitePool,
}
impl SqliteBoardRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
struct ReceiptRow {
    project_id: String,
    source: String,
    status: String,
    selection_sha256: String,
    receipt_json: Option<String>,
}

fn decode(
    row: ReceiptRow,
    project_id: &str,
    digest: Option<&str>,
) -> Result<BoardReceipt, BoardWriteError> {
    if row.project_id != project_id
        || row.source != "board"
        || row.status != "completed"
        || digest.is_some_and(|digest| digest != row.selection_sha256)
    {
        return Err(BoardWriteError::Conflict);
    }
    row.receipt_json
        .and_then(|json| serde_json::from_str::<BoardReceipt>(&json).ok())
        .filter(|receipt| receipt.version == 1 && receipt.project_id == project_id)
        .ok_or_else(|| {
            BoardWriteError::Repository(RepositoryError::integrity("invalid board receipt"))
        })
}

fn closed_for(row: &ReceiptRow, project_id: &str) -> bool {
    row.project_id == project_id && row.source == "board" && row.status == "reviewed"
}

const RECEIPT_QUERY: &str = "SELECT project_id,source,status,selection_sha256,receipt_json
    FROM folder_batch_import_operations WHERE id=?";

async fn check_assets(
    tx: &mut Transaction<'_, Sqlite>,
    board: &PreparedBoard,
) -> Result<(), BoardWriteError> {
    let ids: Vec<_> = board.assets.keys().collect();
    for chunk in ids.chunks(200) {
        let json = serde_json::to_string(chunk)
            .map_err(|error| RepositoryError::serialization("board assets", error.to_string()))?;
        let rows: Vec<(String,String,String)> = sqlx::query_as(
            "SELECT a.id,a.sha256,a.type FROM assets a WHERE a.project_id=? AND a.id IN (SELECT value FROM json_each(?))
             AND (a.type <> 'image' OR (a.category='source_image' AND a.source_task_id IS NULL
               AND EXISTS (SELECT 1 FROM external_asset_imports i WHERE i.asset_id=a.id AND i.project_id=a.project_id
                   AND i.sha256=a.sha256 AND i.media_type='image')))",
        ).bind(&board.project_id).bind(json).fetch_all(&mut **tx).await.map_err(map_sqlx_error)?;
        let current: BTreeMap<_, _> = rows
            .into_iter()
            .map(|(id, digest, kind)| (id, (digest, kind)))
            .collect();
        if let Some(changed) = chunk
            .iter()
            .find(|id| current.get(**id) != board.assets.get(**id))
        {
            let row = board
                .rows
                .iter()
                .position(|row| row.inputs.iter().any(|slot| slot.asset_id == ***changed))
                .unwrap_or_default();
            return Err(BoardWriteError::Row(
                row + 1,
                "输入素材在提交前被删除或更改，请重新选择",
            ));
        }
    }
    Ok(())
}

#[async_trait::async_trait]
impl BoardRepository for SqliteBoardRepository {
    async fn lookup(
        &self,
        project_id: &str,
        operation_id: &str,
        expected_hash: Option<&str>,
    ) -> Result<Option<BoardReceipt>, BoardWriteError> {
        let row = sqlx::query_as::<_, ReceiptRow>(RECEIPT_QUERY)
            .bind(operation_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx_error)?;
        match row {
            Some(row) if expected_hash.is_none() && closed_for(&row, project_id) => Ok(None),
            Some(row) => decode(row, project_id, expected_hash).map(Some),
            None => Ok(None),
        }
    }

    async fn close_uncommitted(
        &self,
        project_id: &str,
        operation_id: &str,
    ) -> Result<Option<BoardReceipt>, BoardWriteError> {
        let mut tx = begin_immediate(&self.pool).await?;
        if let Some(row) = sqlx::query_as::<_, ReceiptRow>(RECEIPT_QUERY)
            .bind(operation_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx_error)?
        {
            return if closed_for(&row, project_id) {
                Ok(None)
            } else {
                decode(row, project_id, None).map(Some)
            };
        }
        // Seal only an uncommitted key. A delayed request holding this key can
        // no longer create rows; an already committed operation always wins.
        // This is a local review marker, never an executable import intent.
        sqlx::query(
            "INSERT INTO folder_batch_import_operations
            (id,project_id,source,manifest_sha256,selection_sha256,stage,status,reservations_json)
            VALUES (?,?,'board','closed','closed','board_closed','reviewed','{}')",
        )
        .bind(operation_id)
        .bind(project_id)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        tx.commit().await.map_err(map_sqlx_error)?;
        Ok(None)
    }

    async fn commit(&self, board: &PreparedBoard) -> Result<BoardReceipt, BoardWriteError> {
        let mut tx = begin_immediate(&self.pool).await?;
        if let Some(row) = sqlx::query_as::<_, ReceiptRow>(RECEIPT_QUERY)
            .bind(&board.operation_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx_error)?
        {
            return decode(row, &board.project_id, Some(&board.request_hash));
        }
        let active: i64 = sqlx::query_scalar(super::generation_definition::ACTIVE_PAIR_SQL)
            .bind(&board.selection.recipe_id)
            .bind(&board.selection.workflow_version_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_sqlx_error)?;
        let digests:Option<(String,String)>=sqlx::query_as(
            "SELECT v.workflow_sha256,r.recipe_sha256 FROM workflow_versions v JOIN recipes r ON r.workflow_version_id=v.id WHERE v.id=? AND r.id=?"
        ).bind(&board.selection.workflow_version_id).bind(&board.selection.recipe_id)
            .fetch_optional(&mut *tx).await.map_err(map_sqlx_error)?;
        if active != 1
            || digests
                .as_ref()
                .is_none_or(|(w, r)| w != &board.workflow_sha256 || r != &board.recipe_sha256)
        {
            return Err(BoardWriteError::StaleGenerator);
        }
        check_assets(&mut tx, board).await?;
        let mut names: HashSet<_> =
            sqlx::query_scalar::<_, String>("SELECT name FROM shots WHERE project_id=?")
                .bind(&board.project_id)
                .fetch_all(&mut *tx)
                .await
                .map_err(map_sqlx_error)?
                .into_iter()
                .map(|name| name.trim().to_lowercase())
                .collect();
        let ordinal: i64 =
            sqlx::query_scalar("SELECT COALESCE(MAX(ordinal),-1) FROM shots WHERE project_id=?")
                .bind(&board.project_id)
                .fetch_one(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
        let entered = super::folder_import_journal::enter_author(&mut tx).await?;
        let mut prompts = Vec::with_capacity(board.rows.len());
        let mut shot_ids = Vec::with_capacity(board.rows.len());
        for (index, row) in board.rows.iter().enumerate() {
            if !names.insert(row.name.to_lowercase()) {
                return Err(BoardWriteError::Row(index + 1, "镜头重名"));
            }
            let ordinal = ordinal
                .checked_add(index as i64 + 1)
                .ok_or(BoardWriteError::Row(index + 1, "镜头序号超出范围"))?;
            let config = &row.config;
            let stamp = format_datetime(config.updated_at);
            sqlx::query("INSERT INTO shots (id,project_id,ordinal,name,prompt_text,created_at,updated_at) VALUES (?,?,?,?, '',?,?)")
                .bind(&config.shot_id).bind(&board.project_id).bind(ordinal).bind(&row.name)
                .bind(&stamp).bind(&stamp).execute(&mut *tx).await.map_err(map_sqlx_error)?;
            prompts.push(ShotStagePromptRecord {
                shot_id: config.shot_id.clone(),
                stage: ShotStage::Video,
                prompt_text: row.prompt.clone(),
                prompt_entry_id: None,
                prompt_version_id: None,
                updated_at: config.updated_at,
            });
            sqlx::query(
                "INSERT INTO shot_stage_configs (shot_id,stage,workflow_version_id,recipe_id,scalar_values_json,updated_at) VALUES (?,'video',?,?,?,?)"
            ).bind(&config.shot_id).bind(&config.workflow_version_id).bind(&config.recipe_id)
                .bind(config.scalar_values.to_string()).bind(&stamp).execute(&mut *tx).await.map_err(map_sqlx_error)?;
            if !row.inputs.is_empty() {
                let scope = ShotVideoInputScope {
                    project_id: board.project_id.clone(),
                    shot_id: config.shot_id.clone(),
                    workflow_version_id: config.workflow_version_id.clone(),
                    recipe_id: config.recipe_id.clone(),
                };
                super::shot_video_input::insert_board_input_set(
                    &mut tx,
                    &scope,
                    &row.inputs,
                    config.updated_at,
                )
                .await?;
            }
            shot_ids.push(config.shot_id.clone());
        }
        super::shot::insert_stage_prompts(&mut tx, &board.project_id, &prompts).await?;
        let result = BoardReceipt {
            version: 1,
            project_id: board.project_id.clone(),
            operation_id: board.operation_id.clone(),
            shot_ids,
        };
        let json = serde_json::to_string(&result)
            .map_err(|error| RepositoryError::serialization("board receipt", error.to_string()))?;
        sqlx::query("INSERT INTO folder_batch_import_operations
            (id,project_id,source,manifest_sha256,selection_sha256,stage,status,reservations_json,receipt_json)
            VALUES (?,?,'board',?,?,'board','completed','{}',?)")
            .bind(&board.operation_id).bind(&board.project_id).bind(&board.request_hash).bind(&board.request_hash)
            .bind(json).execute(&mut *tx).await.map_err(map_sqlx_error)?;
        super::folder_import_journal::leave_author(&mut tx, entered).await?;
        tx.commit().await.map_err(map_sqlx_error)?;
        Ok(result)
    }

    async fn recent(
        &self,
        project_id: &str,
        before: Option<&str>,
        limit: u32,
    ) -> Result<BoardReceiptPage, BoardWriteError> {
        // The cursor is a prior receipt from this project, not a row offset.
        if let Some(id) = before {
            if self.lookup(project_id, id, None).await?.is_none() {
                return Err(BoardWriteError::Conflict);
            }
        }
        let rows = sqlx::query_as::<_,ReceiptRow>(
            "SELECT project_id,source,status,selection_sha256,receipt_json FROM folder_batch_import_operations
             WHERE project_id=?1 AND source='board' AND status='completed'
             AND (?2 IS NULL OR (created_at,id) < (SELECT created_at,id FROM folder_batch_import_operations
                  WHERE project_id=?1 AND id=?2 AND source='board'))
             ORDER BY created_at DESC,id DESC LIMIT ?3"
        ).bind(project_id).bind(before).bind(i64::from(limit)+1)
            .fetch_all(&self.pool).await.map_err(map_sqlx_error)?;
        let has_next = rows.len() > limit as usize;
        let items = rows
            .into_iter()
            .take(limit as usize)
            .map(|row| decode(row, project_id, None))
            .collect::<Result<Vec<_>, _>>()?;
        let next_cursor =
            has_next.then(|| items.last().expect("nonempty page").operation_id.clone());
        Ok(BoardReceiptPage { items, next_cursor })
    }
}
