use crate::error::AppError;
use sqlx::{
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
    Connection, Row, SqlitePool,
};
use std::{path::Path, time::Duration};

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

pub async fn initialize(database_path: &Path) -> Result<SqlitePool, AppError> {
    initialize_with_creation_policy(database_path, true).await
}

pub(crate) async fn initialize_with_creation_policy(
    database_path: &Path,
    allow_creation: bool,
) -> Result<SqlitePool, AppError> {
    // Check before SQLite can create or populate a new file.
    let existing = match std::fs::metadata(database_path) {
        Ok(metadata) => metadata.len() != 0,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && allow_creation => false,
        Err(_) => return Err(AppError::database("无法检查数据库状态；不会执行升级。")),
    };
    if !allow_creation {
        validate_startup_database(database_path, false).await?;
    }
    let options = SqliteConnectOptions::new()
        .filename(database_path)
        .create_if_missing(allow_creation)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(5));

    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await
        .map_err(|_| AppError::database("failed to connect to SQLite"))?;

    configure_pragmas(&pool).await?;
    tracing::info!("database connected");

    if existing {
        backup_database_before_migration(&pool, database_path).await?;
    }

    MIGRATOR.run(&pool).await.map_err(|error| {
        tracing::error!(?error, "database migration failed");
        AppError::database("database migration failed")
    })?;
    tracing::info!("database migration completed");

    Ok(pool)
}

/// Checkpoint and truncate SQLite WAL safely for maintenance/space reclamation.
pub async fn checkpoint_wal(pool: &SqlitePool) -> Result<(), AppError> {
    let row = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .fetch_one(pool)
        .await
        .map_err(|_| AppError::database("failed to checkpoint SQLite WAL"))?;
    let busy: i64 = row
        .try_get(0)
        .map_err(|_| AppError::database("invalid WAL checkpoint result"))?;
    if busy != 0 {
        return Err(AppError::database(
            "数据库仍有活动读取，WAL 尚未合并完成，请稍后重试。",
        ));
    }
    Ok(())
}

/// Mature desktop safety net: before running pending SQLx migrations on an existing
/// database, snapshot `app.db` into `<data_root>/backups/` (retaining the latest 5).
async fn backup_database_before_migration(
    pool: &SqlitePool,
    database_path: &Path,
) -> Result<(), AppError> {
    let fail = || {
        AppError::database(format!(
            "无法创建并验证升级前备份（{}）。本次未执行升级；请检查备份目录权限和磁盘空间后重试。",
            database_path.display()
        ))
    };
    let has_history: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type='table' AND name='_sqlx_migrations')",
    )
    .fetch_one(pool)
    .await
    .map_err(|_| fail())?;
    let applied: std::collections::HashSet<i64> = if has_history {
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success = 1")
            .fetch_all(pool)
            .await
            .map_err(|_| fail())?
            .into_iter()
            .collect()
    } else {
        Default::default()
    };
    if !MIGRATOR.iter().any(|migration| {
        !migration.migration_type.is_down_migration() && !applied.contains(&migration.version)
    }) {
        return Ok(());
    }
    let backup_dir = database_path.parent().ok_or_else(fail)?.join("backups");
    std::fs::create_dir_all(&backup_dir).map_err(|_| fail())?;
    let stamp = uuid::Uuid::new_v4().simple().to_string();
    let applied_version = applied.iter().max().copied().unwrap_or(0);
    let basename = format!("app.db.pre-migrate-v{applied_version}-{stamp}");
    let partial = backup_dir.join(format!("{basename}.partial"));
    let target = backup_dir.join(format!("{basename}.bak"));
    // Reserve our own filename; SQLite VACUUM INTO accepts an empty destination.
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)
        .map_err(|_| fail())?;
    let result = async {
        snapshot_database(pool, &partial)
            .await
            .map_err(|_| fail())?;
        let mut connection = sqlx::SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(&partial)
                .read_only(true),
        )
        .await
        .map_err(|_| fail())?;
        let integrity: Vec<String> = sqlx::query_scalar("PRAGMA quick_check")
            .fetch_all(&mut connection)
            .await
            .map_err(|_| fail())?;
        let version_matches = if has_history {
            let found: std::collections::HashSet<i64> =
                sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success = 1")
                    .fetch_all(&mut connection)
                    .await
                    .map_err(|_| fail())?
                    .into_iter()
                    .collect();
            found == applied
        } else {
            true
        };
        connection.close().await.map_err(|_| fail())?;
        if integrity.as_slice() != ["ok"] || !version_matches {
            return Err(fail());
        }
        std::fs::OpenOptions::new()
            .write(true)
            .open(&partial)
            .and_then(|file| file.sync_all())
            .map_err(|_| fail())?;
        std::fs::rename(&partial, &target).map_err(|_| fail())?;
        Ok(())
    }
    .await;
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result?;
    prune_old_migration_backups(&backup_dir, 5);
    Ok(())
}

/// Confirm the file belongs to Studio without ever creating it or opening it for writes.
pub(crate) async fn validate_startup_database(
    path: &Path,
    check_integrity: bool,
) -> Result<(), AppError> {
    let describe_error = || {
        AppError::initialization(format!(
            "无法确认 {} 是可用的 AI Studio 数据库。请核对原数据目录，不会打开其他库。",
            path.display()
        ))
    };
    let mut connection = sqlx::SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(path)
            .read_only(true)
            .busy_timeout(Duration::from_secs(5)),
    )
    .await
    .map_err(|_| describe_error())?;
    let table_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('projects','workflow_versions','recipes')",
    )
    .fetch_one(&mut connection).await.map_err(|_| describe_error())?;
    if table_count != 3 {
        return Err(describe_error());
    }
    if check_integrity {
        let results: Vec<String> = sqlx::query_scalar("PRAGMA quick_check")
            .fetch_all(&mut connection)
            .await
            .map_err(|_| describe_error())?;
        if results.as_slice() != ["ok"] {
            return Err(describe_error());
        }
    }
    connection.close().await.map_err(|_| describe_error())
}

pub(crate) async fn startup_database_project_count(path: &Path) -> Option<i64> {
    let mut connection = sqlx::SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(path)
            .read_only(true)
            .busy_timeout(Duration::from_secs(2)),
    )
    .await
    .ok()?;
    sqlx::query_scalar("SELECT COUNT(*) FROM projects")
        .fetch_one(&mut connection)
        .await
        .ok()
}

/// SQLite creates a consistent snapshot including committed WAL pages.
pub(crate) async fn snapshot_database(
    pool: &SqlitePool,
    destination: &Path,
) -> Result<(), AppError> {
    sqlx::query("VACUUM INTO ?")
        .bind(destination.to_string_lossy().as_ref())
        .execute(pool)
        .await
        .map_err(|_| AppError::database("无法创建一致的数据库快照"))?;
    Ok(())
}

pub(crate) async fn snapshot_database_file(
    source: &Path,
    destination: &Path,
) -> Result<(), AppError> {
    let options = SqliteConnectOptions::new()
        .filename(source)
        .read_only(true)
        .busy_timeout(Duration::from_secs(5));
    let mut connection = sqlx::SqliteConnection::connect_with(&options)
        .await
        .map_err(|_| AppError::database("无法打开待迁移数据库"))?;
    let result = sqlx::query("VACUUM INTO ?")
        .bind(destination.to_string_lossy().as_ref())
        .execute(&mut connection)
        .await
        .map_err(|_| AppError::database("无法创建迁移数据库快照"));
    let _ = connection.close().await;
    result.map(|_| ())
}

/// Relocate live filesystem pointers in the owned snapshot; historical task provenance stays intact.
pub(crate) async fn rebase_migration_paths(
    database: &Path,
    source: &Path,
    target: &Path,
) -> Result<(), AppError> {
    let options = SqliteConnectOptions::new()
        .filename(database)
        .journal_mode(SqliteJournalMode::Delete);
    let mut connection = sqlx::SqliteConnection::connect_with(&options)
        .await
        .map_err(|_| AppError::database("无法打开迁移副本"))?;
    let result = async {
        let mut transaction = connection
            .begin()
            .await
            .map_err(|_| AppError::database("无法校验迁移副本"))?;
        for (table, column) in [
            ("projects", "root_path"),
            ("assets", "storage_path"),
            ("assets", "thumbnail_path"),
            ("workflow_versions", "package_source_path"),
            ("workflow_runtime_artifacts", "package_source_path"),
        ] {
            let columns = sqlx::query(&format!("PRAGMA table_info({table})"))
                .fetch_all(&mut *transaction)
                .await
                .map_err(|_| AppError::database("迁移副本结构不可用"))?;
            if !columns
                .iter()
                .any(|r| r.try_get::<String, _>("name").ok().as_deref() == Some(column))
            {
                continue;
            }
            let rows = sqlx::query(&format!(
                "SELECT rowid AS row_id, {column} AS path FROM {table} WHERE {column} IS NOT NULL"
            ))
            .fetch_all(&mut *transaction)
            .await
            .map_err(|_| AppError::database("无法读取迁移文件位置"))?;
            for row in rows {
                let value: String = row
                    .try_get("path")
                    .map_err(|_| AppError::database("迁移文件位置无效"))?;
                if let Some(next) = relocated_live_path(&value, source, target) {
                    let next = next.to_string_lossy().into_owned();
                    let id: i64 = row
                        .try_get("row_id")
                        .map_err(|_| AppError::database("迁移副本记录无效"))?;
                    sqlx::query(&format!("UPDATE {table} SET {column}=? WHERE rowid=?"))
                        .bind(next)
                        .bind(id)
                        .execute(&mut *transaction)
                        .await
                        .map_err(|_| AppError::database("无法更新迁移副本文件位置"))?;
                }
            }
        }
        transaction
            .commit()
            .await
            .map_err(|_| AppError::database("无法提交迁移副本"))?;
        let integrity: String = sqlx::query_scalar("PRAGMA quick_check")
            .fetch_one(&mut connection)
            .await
            .map_err(|_| AppError::database("迁移数据库校验失败"))?;
        if integrity != "ok" {
            return Err(AppError::database("迁移数据库完整性检查未通过"));
        }
        Ok(())
    }
    .await;
    let closed = connection
        .close()
        .await
        .map_err(|_| AppError::database("无法关闭迁移副本"));
    result.and(closed)
}

fn relocated_live_path(value: &str, source: &Path, target: &Path) -> Option<std::path::PathBuf> {
    if let Ok(relative) = Path::new(value).strip_prefix(source) {
        return Some(target.join(relative));
    }
    #[cfg(windows)]
    {
        fn normalized(value: &str) -> String {
            let value = value.replace('\\', "/");
            if let Some(rest) = value.strip_prefix("//?/UNC/") {
                format!("//{rest}")
            } else {
                value.strip_prefix("//?/").unwrap_or(&value).to_owned()
            }
        }
        let value = normalized(value);
        let prefix = normalized(source.to_string_lossy().as_ref())
            .trim_end_matches('/')
            .to_owned();
        if value.eq_ignore_ascii_case(&prefix) {
            return Some(target.to_owned());
        }
        if value
            .get(..prefix.len())
            .is_some_and(|part| part.eq_ignore_ascii_case(&prefix))
            && value.as_bytes().get(prefix.len()) == Some(&b'/')
        {
            return Some(target.join(&value[prefix.len() + 1..]));
        }
    }
    None
}

fn prune_old_migration_backups(backup_dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(backup_dir) else {
        return;
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_name().to_str().is_some_and(|name| {
                name.starts_with("app.db.pre-migrate-") && name.ends_with(".bak")
            })
        })
        .map(|entry| {
            let modified = entry.metadata().and_then(|meta| meta.modified()).ok();
            (entry.path(), modified)
        })
        .collect();
    if files.len() <= keep {
        return;
    }
    files.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| right.0.cmp(&left.0)));
    for (path, _) in files.into_iter().skip(keep) {
        let _ = std::fs::remove_file(path);
    }
}

async fn configure_pragmas(pool: &SqlitePool) -> Result<(), AppError> {
    sqlx::query("PRAGMA foreign_keys = ON")
        .execute(pool)
        .await
        .map_err(|_| AppError::database("failed to enable SQLite foreign keys"))?;

    sqlx::query("PRAGMA journal_mode = WAL")
        .fetch_one(pool)
        .await
        .map_err(|_| AppError::database("failed to enable SQLite WAL mode"))?;

    sqlx::query("PRAGMA busy_timeout = 5000")
        .execute(pool)
        .await
        .map_err(|_| AppError::database("failed to set SQLite busy timeout"))?;

    Ok(())
}

/// Build an authentic SQLite test prefix with SQLx checksums, never by
/// dropping objects from the latest schema.
#[cfg(test)]
pub(crate) async fn historical_pool_for_tests(path: &Path, through: i64) -> SqlitePool {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .foreign_keys(true),
        )
        .await
        .expect("isolated historical database");
    let migrations: Vec<_> = MIGRATOR
        .iter()
        .take_while(|m| m.version <= through)
        .cloned()
        .collect();
    assert_eq!(migrations.last().map(|m| m.version), Some(through));
    Migrator {
        migrations: std::borrow::Cow::Owned(migrations),
        ..Migrator::DEFAULT
    }
    .run(&pool)
    .await
    .expect("authentic migration prefix");
    pool
}

/// Test-only: highest numeric prefix among `migrations/NNN_*.sql`, so schema-head
/// assertions follow new migrations without hand-editing every pin.
#[cfg(test)]
pub(crate) fn latest_migration_version_for_tests() -> i64 {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    std::fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            if !name.ends_with(".sql") {
                return None;
            }
            let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<i64>().ok()
        })
        .max()
        .expect("at least one numbered migration")
}

#[cfg(test)]
mod tests {
    use super::initialize;
    use sqlx::SqlitePool;
    use tempfile::tempdir;

    async fn table_count(pool: &SqlitePool) -> i64 {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN \
             ('projects', 'workflows', 'workflow_versions', 'recipes', 'tasks', 'assets', \
              'generation_snapshots', 'task_events', 'presets', 'task_output_assets', \
               'production_batches', 'production_batch_items', 'asset_tags', 'asset_tag_links',
               'asset_favorites', 'project_templates', 'prompt_entries', 'prompt_versions',
               'shots', 'shot_stage_configs', 'shot_reference_assets', 'shot_generation_links',
               'shot_stage_prompts', 'shot_video_input_sets', 'shot_video_input_assets', 'external_asset_imports',
               'asset_video_prompts', 'production_item_reviews', 'benchmark_experiments',
               'benchmark_candidates', 'benchmark_runs', 'benchmark_quality_scores',
               'production_runs', 'production_stages', 'production_stage_items',
               'production_run_templates', 'reference_anchors', 'reference_anchor_assets',
               'asset_versions', 'asset_relations',
               'models', 'model_versions',
               'tools', 'tool_versions', 'tool_capabilities', 'tool_instances',
               'generation_tool_usages', 'generation_asset_versions',
               'production_series', 'production_episodes', 'production_scenes',
               'shot_scene_assignments', 'profile_revisions', 'reference_sets',
               'style_profiles', 'character_profiles', 'scene_profiles', 'prop_profiles',
               'costume_variants', 'reference_set_items', 'shot_profile_bindings',
               'shot_reference_set_bindings', 'consistency_scope_profile_bindings',
               'consistency_scope_reference_set_bindings', 'production_preparation_snapshots',
               'script_sources', 'script_import_drafts',
               'production_package_batch_bindings', 'project_workflow_bindings',
               'workflow_runtime_artifacts', 'workflow_recipe_promotions',
               'workflow_recipe_runtime_states', 'artifact_reviews', 'app_repair_jobs')",
        )
        .fetch_one(pool)
        .await
        .expect("schema query should succeed")
    }

    #[tokio::test]
    async fn migration_runs_against_temporary_sqlite() {
        let temporary_directory = tempdir().expect("temporary directory should be created");
        let database_path = temporary_directory.path().join("app.db");

        let pool = initialize(&database_path)
            .await
            .expect("migration should succeed");

        assert_eq!(table_count(&pool).await, 74);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT MAX(version) FROM _sqlx_migrations",)
                .fetch_one(&pool)
                .await
                .expect("latest migration should be readable"),
            crate::infrastructure::database::pool::latest_migration_version_for_tests()
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("PRAGMA foreign_keys")
                .fetch_one(&pool)
                .await
                .expect("foreign keys pragma should be readable"),
            1
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>("PRAGMA journal_mode")
                .fetch_one(&pool)
                .await
                .expect("journal mode pragma should be readable")
                .to_ascii_lowercase(),
            "wal"
        );
        let prompt_columns = sqlx::query_scalar::<_, String>(
            "SELECT name FROM pragma_table_info('asset_video_prompts') ORDER BY cid",
        )
        .fetch_all(&pool)
        .await
        .expect("asset video prompt columns should be readable");
        assert_eq!(
            prompt_columns,
            vec!["asset_id", "project_id", "prompt_text", "updated_at"]
        );
        let workflow_version_columns = sqlx::query_scalar::<_, String>(
            "SELECT name FROM pragma_table_info('workflow_versions') WHERE name = 'package_name'",
        )
        .fetch_all(&pool)
        .await
        .expect("workflow version metadata should be readable");
        assert_eq!(workflow_version_columns, vec!["package_name"]);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM workflow_recipe_promotions",)
                .fetch_one(&pool)
                .await
                .expect("promotion table should be readable"),
            0
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM workflow_recipe_runtime_states",)
                .fetch_one(&pool)
                .await
                .expect("recipe runtime state table should be readable"),
            0
        );
        let project_workflow_binding_columns = sqlx::query_scalar::<_, String>(
            "SELECT name FROM pragma_table_info('project_workflow_bindings') ORDER BY cid",
        )
        .fetch_all(&pool)
        .await
        .expect("project workflow binding columns should be readable");
        assert_eq!(
            project_workflow_binding_columns,
            vec![
                "project_id",
                "stage",
                "mode",
                "workflow_version_id",
                "recipe_id",
                "created_at",
                "updated_at",
                "revision",
                "binding_instance_id"
            ]
        );
        let project_workflow_binding_primary_key = sqlx::query_scalar::<_, String>(
            "SELECT name FROM pragma_table_info('project_workflow_bindings')
             WHERE pk > 0 ORDER BY pk",
        )
        .fetch_all(&pool)
        .await
        .expect("project workflow binding primary key should be readable");
        assert_eq!(
            project_workflow_binding_primary_key,
            vec!["project_id", "stage", "mode"]
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM project_workflow_bindings
                 WHERE revision < 1 OR binding_instance_id IS NULL OR trim(binding_instance_id) = ''",
            )
            .fetch_one(&pool)
            .await
            .expect("binding OCC columns should be valid"),
            0
        );
        let runtime_state_columns = sqlx::query_scalar::<_, String>(
            "SELECT name FROM pragma_table_info('workflow_runtime_states') WHERE name IN ('archived', 'archived_at') ORDER BY cid",
        )
        .fetch_all(&pool)
        .await
        .expect("workflow archive metadata should be readable");
        assert_eq!(runtime_state_columns, vec!["archived", "archived_at"]);
        let telemetry_columns = sqlx::query_scalar::<_, String>(
            "SELECT name FROM pragma_table_info('tasks') WHERE name IN
             ('generation_execution_id', 'compiled_workflow_sha256', 'runtime_profile',
              'concurrency_class', 'prepare_started_at', 'prepared_at', 'submitted_at',
              'execution_started_at', 'execution_finished_at', 'collection_finished_at')
             ORDER BY cid",
        )
        .fetch_all(&pool)
        .await
        .expect("task telemetry metadata should be readable");
        assert_eq!(telemetry_columns.len(), 10);
        let idempotency_columns = sqlx::query_scalar::<_, String>(
            "SELECT name FROM pragma_table_info('tasks') WHERE name IN
             ('submission_idempotency_key', 'submission_attempt', 'parent_task_id')
             ORDER BY cid",
        )
        .fetch_all(&pool)
        .await
        .expect("submission identity metadata should be readable");
        assert_eq!(
            idempotency_columns,
            vec![
                "submission_idempotency_key",
                "submission_attempt",
                "parent_task_id"
            ]
        );
        let model_columns = sqlx::query_scalar::<_, String>(
            "SELECT name FROM pragma_table_info('models') ORDER BY cid",
        )
        .fetch_all(&pool)
        .await
        .expect("model columns should be readable");
        assert_eq!(
            model_columns,
            vec![
                "id",
                "name",
                "provider",
                "type",
                "description",
                "metadata_json",
                "created_at"
            ]
        );
        let model_version_columns = sqlx::query_scalar::<_, String>(
            "SELECT name FROM pragma_table_info('model_versions') ORDER BY cid",
        )
        .fetch_all(&pool)
        .await
        .expect("model version columns should be readable");
        assert_eq!(
            model_version_columns,
            vec![
                "id",
                "model_id",
                "version",
                "capabilities_json",
                "parameter_schema_json",
                "created_at"
            ]
        );
        for (table, column) in [
            ("prompt_versions", "model_version_id"),
            ("generation_snapshots", "model_version_id"),
        ] {
            assert_eq!(
                sqlx::query_scalar::<_, i64>(&format!(
                    "SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name = '{column}'"
                ))
                .fetch_one(&pool)
                .await
                .expect("model provenance column should be readable"),
                1
            );
        }
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'index' AND name = 'idx_tasks_project_submission_idempotency'",
            )
            .fetch_one(&pool)
            .await
            .expect("submission identity index should be readable"),
            1
        );

        sqlx::query(
            "INSERT INTO projects (id, name, root_path, created_at, updated_at)
             VALUES ('project-migration', 'Migration', 'C:/migration', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("migration project fixture should insert");
        sqlx::query(
            "INSERT INTO assets (id, project_id, type, category, name, original_name, storage_path, sha256, mime_type, width, height, file_size, metadata_json, created_at, updated_at)
             VALUES ('asset-migration', 'project-migration', 'image', 'source_image', 'Image', 'image.png', 'C:/migration/image.png', 'sha', 'image/png', 1, 1, 1, '{}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("migration asset fixture should insert");
        sqlx::query(
            "INSERT INTO asset_video_prompts (asset_id, project_id, prompt_text, updated_at)
             VALUES ('asset-migration', 'project-migration', 'move slowly', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("asset video prompt fixture should insert");
        sqlx::query("DELETE FROM assets WHERE id = 'asset-migration'")
            .execute(&pool)
            .await
            .expect("asset deletion should succeed");
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM asset_video_prompts WHERE asset_id = 'asset-migration'",
            )
            .fetch_one(&pool)
            .await
            .expect("asset video prompt count should be readable"),
            0
        );

        pool.close().await;
        assert!(database_path.is_file());
    }

    #[tokio::test]
    async fn migration_requires_verified_snapshot_of_existing_database() {
        let temporary = tempdir().unwrap();
        let path = temporary.path().join("app.db");
        let backup_dir = temporary.path().join("backups");
        let head = super::latest_migration_version_for_tests();
        let mut historical = sqlx::migrate::Migrator::DEFAULT;
        historical.migrations = std::borrow::Cow::Owned(
            super::MIGRATOR
                .iter()
                .filter(|m| m.version < head)
                .cloned()
                .collect(),
        );
        let legacy = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(&path)
                    .create_if_missing(true)
                    .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal),
            )
            .await
            .unwrap();
        historical.run(&legacy).await.unwrap();
        sqlx::query(
            "INSERT INTO projects (id, name, root_path, created_at, updated_at)
                     VALUES ('backup-fixture', 'before upgrade', 'fixture', '0', '0')",
        )
        .execute(&legacy)
        .await
        .unwrap();
        let version = "SELECT MAX(version) FROM _sqlx_migrations WHERE success=1";
        let old_version: i64 = sqlx::query_scalar(version)
            .fetch_one(&legacy)
            .await
            .unwrap();

        std::fs::write(&backup_dir, b"backup directory blocked").unwrap();
        let error = super::initialize_with_creation_policy(&path, false)
            .await
            .unwrap_err();
        assert!(error.message.contains("未执行升级"));
        assert_eq!(
            sqlx::query_scalar::<_, i64>(version)
                .fetch_one(&legacy)
                .await
                .unwrap(),
            old_version
        );

        std::fs::remove_file(&backup_dir).unwrap();
        let upgraded = super::initialize_with_creation_policy(&path, false)
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(version)
                .fetch_one(&upgraded)
                .await
                .unwrap(),
            head
        );
        let entries: Vec<_> = std::fs::read_dir(&backup_dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].extension().unwrap(), "bak");
        let snapshot = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(&entries[0])
                    .read_only(true),
            )
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(version)
                .fetch_one(&snapshot)
                .await
                .unwrap(),
            old_version
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT name FROM projects WHERE id='backup-fixture'")
                .fetch_one(&snapshot)
                .await
                .unwrap(),
            "before upgrade"
        );
        snapshot.close().await;
        upgraded.close().await;
        legacy.close().await;
    }

    #[tokio::test]
    async fn first_start_and_current_schema_do_not_require_backup_directory() {
        let temporary = tempdir().unwrap();
        let path = temporary.path().join("app.db");
        std::fs::write(temporary.path().join("backups"), b"not a directory").unwrap();
        initialize(&path).await.unwrap().close().await;
        super::initialize_with_creation_policy(&path, false)
            .await
            .unwrap()
            .close()
            .await;
    }

    #[tokio::test]
    async fn repeated_migration_is_safe() {
        let temporary_directory = tempdir().expect("temporary directory should be created");
        let database_path = temporary_directory.path().join("app.db");

        let first_pool = initialize(&database_path)
            .await
            .expect("first migration should succeed");
        first_pool.close().await;

        let second_pool = initialize(&database_path)
            .await
            .expect("second migration should succeed");
        assert_eq!(table_count(&second_pool).await, 74);
        second_pool.close().await;
    }

    #[tokio::test]
    async fn migration_042_backfills_historical_binding_occ_identity() {
        let temporary_directory = tempdir().expect("temporary directory should be created");
        let database_path = temporary_directory.path().join("pre-042.db");
        // Exercise a real pre-042 database, not the newest schema with a marker
        // removed. Later migrations must not weaken this historical upgrade probe.
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&database_path)
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .expect("legacy database should open");
        let mut historical = sqlx::migrate::Migrator::new(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations"),
        )
        .await
        .expect("historical migrations should load");
        historical.migrations = std::borrow::Cow::Owned(
            historical
                .iter()
                .filter(|m| m.version <= 41)
                .cloned()
                .collect(),
        );
        historical
            .run(&pool)
            .await
            .expect("schema through 041 should initialize");

        sqlx::query(
            "INSERT INTO projects (id, name, root_path, created_at, updated_at)
             VALUES
               ('legacy-binding-project', 'Legacy binding project', 'C:/legacy',
                '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
               ('legacy-binding-project-2', 'Legacy binding project 2', 'C:/legacy-2',
                '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("legacy projects should insert");
        sqlx::query(
            "INSERT INTO project_workflow_bindings
             (project_id, stage, mode, workflow_version_id, recipe_id, created_at, updated_at)
             VALUES
               ('legacy-binding-project', 'IMAGE', 'DEFAULT', 'legacy-image-version', 'legacy-image-recipe',
                '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
               ('legacy-binding-project', 'VIDEO', 'DEFAULT', 'legacy-video-version', 'legacy-video-recipe',
                '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("historical binding rows should insert");
        pool.close().await;

        let upgraded = initialize(&database_path)
            .await
            .expect("042 should upgrade the legacy binding schema");
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT MAX(version) FROM _sqlx_migrations")
                .fetch_one(&upgraded)
                .await
                .expect("latest migration should be readable"),
            crate::infrastructure::database::pool::latest_migration_version_for_tests()
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM _sqlx_migrations WHERE version = 42 AND success = 1"
            )
            .fetch_one(&upgraded)
            .await
            .expect("042 marker should be readable"),
            1
        );
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT revision, binding_instance_id
             FROM project_workflow_bindings
             WHERE project_id = 'legacy-binding-project'
             ORDER BY stage",
        )
        .fetch_all(&upgraded)
        .await
        .expect("upgraded bindings should be readable");
        assert_eq!(rows.len(), 2);
        assert!(rows
            .iter()
            .all(|(revision, instance_id)| { *revision == 1 && !instance_id.trim().is_empty() }));
        assert_ne!(rows[0].1, rows[1].1);
        upgraded.close().await;
    }

    #[tokio::test]
    async fn migration_033_through_038_preserves_rows_and_migrates_exact_artifact_review_links() {
        let temporary_directory = tempdir().expect("temporary directory should be created");
        let database_path = temporary_directory.path().join("legacy-032.db");
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&database_path)
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .expect("legacy database should connect");

        for migration in [
            include_str!("../../../migrations/001_initial.sql"),
            include_str!("../../../migrations/002_browse_indexes.sql"),
            include_str!("../../../migrations/003_presets.sql"),
            include_str!("../../../migrations/004_video_outputs.sql"),
            include_str!("../../../migrations/005_workflow_runtime_state.sql"),
            include_str!("../../../migrations/006_production_queue.sql"),
            include_str!("../../../migrations/007_production_queue_operations.sql"),
            include_str!("../../../migrations/008_organization.sql"),
            include_str!("../../../migrations/009_prompt_library.sql"),
            include_str!("../../../migrations/010_shot_production.sql"),
            include_str!("../../../migrations/011_asset_video_prompt.sql"),
            include_str!("../../../migrations/012_production_item_review.sql"),
            include_str!("../../../migrations/013_workflow_archive_and_package_metadata.sql"),
            include_str!("../../../migrations/014_workflow_benchmark.sql"),
            include_str!("../../../migrations/015_runtime_provenance.sql"),
            include_str!("../../../migrations/016_generation_telemetry.sql"),
            include_str!("../../../migrations/017_submission_idempotency.sql"),
            include_str!("../../../migrations/018_production_orchestrator.sql"),
            include_str!("../../../migrations/019_shot_stage_prompts.sql"),
            include_str!("../../../migrations/020_reference_anchors.sql"),
            include_str!("../../../migrations/021_production_structure.sql"),
            include_str!("../../../migrations/022_consistency_profiles_and_reference_sets.sql"),
            include_str!("../../../migrations/023_consistency_scope_bindings.sql"),
            include_str!("../../../migrations/024_production_preparation_snapshots.sql"),
            include_str!("../../../migrations/025_script_draft_foundation.sql"),
            include_str!("../../../migrations/026_production_package_batch_bindings.sql"),
            include_str!("../../../migrations/027_project_workflow_bindings.sql"),
            include_str!("../../../migrations/028_workflow_registry_v2.sql"),
            include_str!(
                "../../../migrations/029_workflow_registry_runtime_artifact_reconciliation.sql"
            ),
            include_str!("../../../migrations/030_workflow_recipe_promotions.sql"),
            include_str!("../../../migrations/031_workflow_recipe_archive_state.sql"),
            include_str!("../../../migrations/032_external_production_handoffs.sql"),
        ] {
            sqlx::raw_sql(migration)
                .execute(&pool)
                .await
                .expect("pre-033 migrations should apply");
        }

        sqlx::query(
            "INSERT INTO projects (id, name, root_path, created_at, updated_at)
             VALUES ('legacy-v2-project', 'Legacy v2', 'C:/legacy-v2',
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("legacy project fixture should insert");
        sqlx::query(
            "INSERT INTO workflows
             (id, name, category, mode, current_version_id, created_at, updated_at)
             VALUES ('legacy-v2-workflow', 'Legacy workflow', 'image', 'text_to_image',
                     'legacy-v2-version', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("legacy workflow fixture should insert");
        sqlx::query(
            "INSERT INTO workflow_versions
             (id, workflow_id, version, api_workflow_json, workflow_sha256, created_at)
             VALUES ('legacy-v2-version', 'legacy-v2-workflow', '1', '{}', 'legacy-sha',
                     '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("legacy workflow version fixture should insert");
        sqlx::query(
            "INSERT INTO recipes
             (id, workflow_version_id, version, schema_version, recipe_yaml, recipe_sha256, created_at)
             VALUES ('legacy-v2-recipe', 'legacy-v2-version', '1', 1, 'schema_version: 1',
                     'legacy-recipe-sha', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("legacy recipe fixture should insert");
        sqlx::query(
            "INSERT INTO tasks
             (id, project_id, workflow_id, workflow_version_id, recipe_id, status, created_at)
             VALUES ('legacy-v2-task', 'legacy-v2-project', 'legacy-v2-workflow',
                     'legacy-v2-version', 'legacy-v2-recipe', 'SUCCEEDED',
                     '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("legacy task fixture should insert");
        sqlx::query(
            "INSERT INTO assets
             (id, project_id, type, category, name, original_name, storage_path, sha256,
              mime_type, width, height, file_size, source_task_id, metadata_json, created_at, updated_at)
             VALUES ('ast_legacy_v2_asset', 'legacy-v2-project', 'image', 'source_image',
                     'Legacy asset', 'legacy.png', 'C:/legacy-v2/legacy.png', 'asset-sha',
                     'image/png', 1280, 720, 1024, 'legacy-v2-task', '{}',
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("legacy asset fixture should insert");
        sqlx::query(
            "INSERT INTO assets
             (id, project_id, type, category, name, original_name, storage_path, sha256,
              mime_type, width, height, file_size, source_task_id, metadata_json, created_at, updated_at)
             VALUES ('ast_legacy_v2_unreviewed', 'legacy-v2-project', 'image', 'source_image',
                     'Unreviewed output', 'other.png', 'C:/legacy-v2/other.png', 'other-sha',
                     'image/png', 1280, 720, 2048, 'legacy-v2-task', '{}',
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("unreviewed output fixture should insert");
        sqlx::query(
            "INSERT INTO production_batches
             (id, project_id, name, status, continue_on_failure, created_at, updated_at)
             VALUES ('legacy-v2-batch', 'legacy-v2-project', 'Legacy batch', 'COMPLETED', 0,
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("legacy batch fixture should insert");
        sqlx::query(
            "INSERT INTO production_batch_items
             (id, batch_id, ordinal, workflow_version_id, recipe_id, values_json, status,
              created_at, updated_at)
             VALUES ('legacy-v2-item', 'legacy-v2-batch', 0, 'legacy-v2-version',
                     'legacy-v2-recipe', '{}', 'SUCCEEDED',
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("legacy batch item fixture should insert");
        sqlx::query(
            "INSERT INTO shots
             (id, project_id, ordinal, name, prompt_text, created_at, updated_at)
             VALUES ('legacy-v2-shot', 'legacy-v2-project', 0, 'Legacy shot', 'legacy prompt',
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("legacy shot fixture should insert");
        sqlx::query(
            "INSERT INTO production_item_reviews
             (id, project_id, production_batch_id, production_batch_item_id, task_id,
              result_asset_id, review_status, review_note, version, lineage_key,
              parent_batch_id, parent_item_id, created_at, updated_at)
             VALUES ('legacy-v2-review', 'legacy-v2-project', 'legacy-v2-batch',
                     'legacy-v2-item', 'legacy-v2-task', 'ast_legacy_v2_asset', 'APPROVED',
                     'preserve me', 1, 'legacy-v2-lineage', NULL, NULL,
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("legacy review fixture should insert");
        sqlx::query(
            "INSERT INTO task_output_assets (task_id, output_id, ordinal, asset_id, created_at)
             VALUES ('legacy-v2-task', 'legacy-output', 0, 'ast_legacy_v2_asset',
                     '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("legacy output mapping should insert");
        sqlx::query(
            "INSERT INTO task_output_assets (task_id, output_id, ordinal, asset_id, created_at)
             VALUES ('legacy-v2-task', 'legacy-output-unreviewed', 0,
                     'ast_legacy_v2_unreviewed', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("unreviewed output mapping should insert");

        let before: (i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT
               (SELECT COUNT(*) FROM projects WHERE id = 'legacy-v2-project'),
               (SELECT COUNT(*) FROM assets WHERE id = 'ast_legacy_v2_asset'),
               (SELECT COUNT(*) FROM shots WHERE id = 'legacy-v2-shot'),
               (SELECT COUNT(*) FROM tasks WHERE id = 'legacy-v2-task'),
               (SELECT COUNT(*) FROM production_item_reviews WHERE id = 'legacy-v2-review')",
        )
        .fetch_one(&pool)
        .await
        .expect("legacy row snapshot should be readable");

        sqlx::raw_sql(include_str!(
            "../../../migrations/033_asset_library_data_layer.sql"
        ))
        .execute(&pool)
        .await
        .expect("migration 033 should apply to the legacy database");

        let after: (i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT
               (SELECT COUNT(*) FROM projects WHERE id = 'legacy-v2-project'),
               (SELECT COUNT(*) FROM assets WHERE id = 'ast_legacy_v2_asset'),
               (SELECT COUNT(*) FROM shots WHERE id = 'legacy-v2-shot'),
               (SELECT COUNT(*) FROM tasks WHERE id = 'legacy-v2-task'),
               (SELECT COUNT(*) FROM production_item_reviews WHERE id = 'legacy-v2-review')",
        )
        .fetch_one(&pool)
        .await
        .expect("post-033 row snapshot should be readable");
        assert_eq!(after, before);
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name IN ('asset_versions', 'asset_relations')",
            )
            .fetch_one(&pool)
            .await
            .expect("new asset library tables should be readable"),
            2
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("PRAGMA foreign_keys")
                .fetch_one(&pool)
                .await
                .expect("foreign keys pragma should be readable"),
            1
        );
        sqlx::raw_sql(include_str!(
            "../../../migrations/034_prompt_studio_model_foundation.sql"
        ))
        .execute(&pool)
        .await
        .expect("migration 034 should apply to the legacy database");

        let after_034: (i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT
               (SELECT COUNT(*) FROM projects WHERE id = 'legacy-v2-project'),
               (SELECT COUNT(*) FROM assets WHERE id = 'ast_legacy_v2_asset'),
               (SELECT COUNT(*) FROM shots WHERE id = 'legacy-v2-shot'),
               (SELECT COUNT(*) FROM tasks WHERE id = 'legacy-v2-task'),
               (SELECT COUNT(*) FROM production_item_reviews WHERE id = 'legacy-v2-review')",
        )
        .fetch_one(&pool)
        .await
        .expect("post-034 row snapshot should be readable");
        assert_eq!(after_034, before);
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name IN ('models', 'model_versions')",
            )
            .fetch_one(&pool)
            .await
            .expect("model tables should be readable"),
            2
        );
        for (table, column) in [
            ("prompt_versions", "model_version_id"),
            ("generation_snapshots", "model_version_id"),
        ] {
            assert_eq!(
                sqlx::query_scalar::<_, i64>(&format!(
                    "SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name = '{column}'"
                ))
                .fetch_one(&pool)
                .await
                .expect("model provenance column should be readable"),
                1
            );
        }
        sqlx::raw_sql(include_str!(
            "../../../migrations/035_local_tool_hub_data_foundation.sql"
        ))
        .execute(&pool)
        .await
        .expect("migration 035 should apply to the legacy database");

        let after_035: (i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT
               (SELECT COUNT(*) FROM projects WHERE id = 'legacy-v2-project'),
               (SELECT COUNT(*) FROM assets WHERE id = 'ast_legacy_v2_asset'),
               (SELECT COUNT(*) FROM shots WHERE id = 'legacy-v2-shot'),
               (SELECT COUNT(*) FROM tasks WHERE id = 'legacy-v2-task'),
               (SELECT COUNT(*) FROM production_item_reviews WHERE id = 'legacy-v2-review')",
        )
        .fetch_one(&pool)
        .await
        .expect("post-035 row snapshot should be readable");
        assert_eq!(after_035, before);
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name IN
                 ('tools', 'tool_versions', 'tool_capabilities', 'tool_instances')",
            )
            .fetch_one(&pool)
            .await
            .expect("tool tables should be readable"),
            4
        );
        sqlx::raw_sql(include_str!(
            "../../../migrations/036_provenance_lineage.sql"
        ))
        .execute(&pool)
        .await
        .expect("migration 036 should apply to the legacy database");
        let after_036: (i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT
               (SELECT COUNT(*) FROM projects WHERE id = 'legacy-v2-project'),
               (SELECT COUNT(*) FROM assets WHERE id = 'ast_legacy_v2_asset'),
               (SELECT COUNT(*) FROM shots WHERE id = 'legacy-v2-shot'),
               (SELECT COUNT(*) FROM tasks WHERE id = 'legacy-v2-task'),
               (SELECT COUNT(*) FROM production_item_reviews WHERE id = 'legacy-v2-review')",
        )
        .fetch_one(&pool)
        .await
        .expect("post-036 row snapshot should be readable");
        assert_eq!(after_036, before);
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name IN
                 ('generation_tool_usages', 'generation_asset_versions')",
            )
            .fetch_one(&pool)
            .await
            .expect("lineage tables should be readable"),
            2
        );
        sqlx::raw_sql(include_str!(
            "../../../migrations/037_prompt_version_provenance.sql"
        ))
        .execute(&pool)
        .await
        .expect("migration 037 should apply to the legacy database");
        sqlx::raw_sql(include_str!("../../../migrations/038_artifact_review.sql"))
            .execute(&pool)
            .await
            .expect("migration 038 should apply to the legacy database");
        let migrated_review: (String, String) = sqlx::query_as(
            "SELECT decision, comment FROM artifact_reviews
             WHERE project_id = 'legacy-v2-project' AND artifact_id = 'ast_legacy_v2_asset'",
        )
        .fetch_one(&pool)
        .await
        .expect("exact legacy artifact review should migrate");
        assert_eq!(
            migrated_review,
            ("APPROVED".to_owned(), "preserve me".to_owned())
        );
        let unlinked_review: (String, String) = sqlx::query_as(
            "SELECT decision, comment FROM artifact_reviews
             WHERE project_id = 'legacy-v2-project' AND artifact_id = 'ast_legacy_v2_unreviewed'",
        )
        .fetch_one(&pool)
        .await
        .expect("unlinked output should remain pending, not inherit another output review");
        assert_eq!(unlinked_review, ("PENDING".to_owned(), String::new()));
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM production_item_reviews WHERE id = 'legacy-v2-review'",
            )
            .fetch_one(&pool)
            .await
            .expect("legacy review should remain available"),
            1
        );
        pool.close().await;
    }

    #[tokio::test]
    async fn adding_migrations_011_to_018_preserves_existing_project_runtime_rows() {
        let temporary_directory = tempdir().expect("temporary directory should be created");
        let database_path = temporary_directory.path().join("legacy-app.db");
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&database_path)
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .expect("legacy database should connect");

        for migration in [
            include_str!("../../../migrations/001_initial.sql"),
            include_str!("../../../migrations/002_browse_indexes.sql"),
            include_str!("../../../migrations/003_presets.sql"),
            include_str!("../../../migrations/004_video_outputs.sql"),
            include_str!("../../../migrations/005_workflow_runtime_state.sql"),
            include_str!("../../../migrations/006_production_queue.sql"),
            include_str!("../../../migrations/007_production_queue_operations.sql"),
            include_str!("../../../migrations/008_organization.sql"),
            include_str!("../../../migrations/009_prompt_library.sql"),
            include_str!("../../../migrations/010_shot_production.sql"),
        ] {
            sqlx::raw_sql(migration)
                .execute(&pool)
                .await
                .expect("legacy migrations should apply");
        }

        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&pool)
            .await
            .expect("legacy foreign keys should be enabled");
        sqlx::query("INSERT INTO projects (id, name, root_path, created_at, updated_at) VALUES ('legacy-project', 'Legacy', 'C:/legacy', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO workflows (id, name, category, mode, current_version_id, created_at, updated_at) VALUES ('legacy-workflow', 'Legacy', 'image', 'text_to_image', 'legacy-version', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO workflow_versions (id, workflow_id, version, api_workflow_json, workflow_sha256, created_at) VALUES ('legacy-version', 'legacy-workflow', '1', '{}', 'sha', '2026-01-01T00:00:00Z')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO recipes (id, workflow_version_id, version, schema_version, recipe_yaml, recipe_sha256, created_at) VALUES ('legacy-recipe', 'legacy-version', '1', 1, 'schema_version: 1', 'sha', '2026-01-01T00:00:00Z')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO tasks (id, project_id, workflow_id, workflow_version_id, recipe_id, status, created_at) VALUES ('legacy-task', 'legacy-project', 'legacy-workflow', 'legacy-version', 'legacy-recipe', 'SUCCEEDED', '2026-01-01T00:00:00Z')")
            .execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO task_events
             (id, task_id, sequence, event_type, payload_json, created_at)
             VALUES (
                'legacy-submission-event', 'legacy-task', 1,
                'TASK_SUBMISSION_PREPARED',
                ?,
                '2026-01-01T00:00:01Z'
             )",
        )
        .bind(r#"{"submissionIdempotencyKey":"legacy-request"}"#)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO assets (id, project_id, type, category, name, original_name, storage_path, sha256, mime_type, width, height, file_size, metadata_json, created_at, updated_at) VALUES ('legacy-asset', 'legacy-project', 'image', 'source_image', 'Legacy', 'legacy.png', 'C:/legacy/legacy.png', 'sha', 'image/png', 1, 1, 1, '{}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO production_batches (id, project_id, name, status, continue_on_failure, created_at, updated_at) VALUES ('legacy-batch', 'legacy-project', 'Legacy', 'COMPLETED', 0, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO production_batch_items (id, batch_id, ordinal, workflow_version_id, recipe_id, values_json, status, created_at, updated_at) VALUES ('legacy-item', 'legacy-batch', 0, 'legacy-version', 'legacy-recipe', '{}', 'SUCCEEDED', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO shots (id, project_id, ordinal, name, prompt_text, created_at, updated_at) VALUES ('legacy-shot', 'legacy-project', 0, 'Legacy shot', 'legacy', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')")
            .execute(&pool).await.unwrap();

        let before: (i64, i64, i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT
               (SELECT COUNT(*) FROM projects WHERE id = 'legacy-project'),
               (SELECT COUNT(*) FROM tasks WHERE id = 'legacy-task'),
               (SELECT COUNT(*) FROM assets WHERE id = 'legacy-asset'),
               (SELECT COUNT(*) FROM production_batches WHERE id = 'legacy-batch'),
               (SELECT COUNT(*) FROM production_batch_items WHERE id = 'legacy-item'),
               (SELECT COUNT(*) FROM shots WHERE id = 'legacy-shot'),
               (SELECT COUNT(*) FROM shot_generation_links)",
        )
        .fetch_one(&pool)
        .await
        .expect("legacy snapshot should be readable");

        sqlx::raw_sql(include_str!(
            "../../../migrations/011_asset_video_prompt.sql"
        ))
        .execute(&pool)
        .await
        .expect("migration 011 should apply to the legacy database");

        for migration in [
            include_str!("../../../migrations/012_production_item_review.sql"),
            include_str!("../../../migrations/013_workflow_archive_and_package_metadata.sql"),
            include_str!("../../../migrations/014_workflow_benchmark.sql"),
            include_str!("../../../migrations/015_runtime_provenance.sql"),
            include_str!("../../../migrations/016_generation_telemetry.sql"),
            include_str!("../../../migrations/017_submission_idempotency.sql"),
            include_str!("../../../migrations/018_production_orchestrator.sql"),
        ] {
            sqlx::raw_sql(migration)
                .execute(&pool)
                .await
                .expect("migrations 012-018 should apply to the 011 database");
        }

        let after: (i64, i64, i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT
               (SELECT COUNT(*) FROM projects WHERE id = 'legacy-project'),
               (SELECT COUNT(*) FROM tasks WHERE id = 'legacy-task'),
               (SELECT COUNT(*) FROM assets WHERE id = 'legacy-asset'),
               (SELECT COUNT(*) FROM production_batches WHERE id = 'legacy-batch'),
               (SELECT COUNT(*) FROM production_batch_items WHERE id = 'legacy-item'),
               (SELECT COUNT(*) FROM shots WHERE id = 'legacy-shot'),
               (SELECT COUNT(*) FROM shot_generation_links)",
        )
        .fetch_one(&pool)
        .await
        .expect("legacy snapshot should remain readable");
        assert_eq!(after, before);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("PRAGMA foreign_keys")
                .fetch_one(&pool)
                .await
                .expect("legacy foreign keys pragma should be readable"),
            1
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN
                ('production_item_reviews', 'benchmark_experiments', 'benchmark_candidates',
                 'benchmark_runs', 'benchmark_quality_scores', 'production_runs',
                 'production_stages', 'production_stage_items', 'production_run_templates')",
            )
            .fetch_one(&pool)
            .await
            .expect("post-011 tables should be readable"),
            9
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name IN
                 ('idx_benchmark_runs_experiment_candidate', 'idx_benchmark_runs_task',
                  'idx_benchmark_quality_candidate', 'idx_production_runs_project_updated',
                  'idx_production_stages_run_status', 'idx_production_stage_items_task',
                  'idx_production_run_templates_project')",
            )
            .fetch_one(&pool)
            .await
            .expect("orchestrator indexes should be readable"),
            7
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name IN
                 ('idx_tasks_project_submission_idempotency', 'idx_production_runs_project_status',
                  'idx_production_stages_batch', 'idx_production_stage_items_asset',
                  'idx_production_stage_items_source_asset')",
            )
            .fetch_one(&pool)
            .await
            .expect("lineage indexes should be readable"),
            5
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>(
                "SELECT name FROM pragma_table_info('workflow_versions') WHERE name = 'package_name'",
            )
            .fetch_one(&pool)
            .await
            .expect("workflow package metadata should be readable"),
            "package_name"
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM pragma_table_info('tasks') WHERE name IN
                 ('app_version', 'build_commit', 'workflow_version', 'workflow_sha256',
                  'recipe_version', 'recipe_sha256', 'package_name', 'package_source_path',
                  'dynamic_binding_targets_json')",
            )
            .fetch_one(&pool)
            .await
            .expect("task runtime provenance columns should be readable"),
            9
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM pragma_table_info('tasks') WHERE name IN
                 ('generation_execution_id', 'compiled_workflow_sha256', 'runtime_profile',
                  'concurrency_class', 'prepare_started_at', 'prepared_at', 'submitted_at',
                  'execution_started_at', 'execution_finished_at', 'collection_finished_at')",
            )
            .fetch_one(&pool)
            .await
            .expect("task telemetry columns should be readable"),
            10
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>(
                "SELECT submission_idempotency_key FROM tasks WHERE id = 'legacy-task'",
            )
            .fetch_one(&pool)
            .await
            .expect("legacy submission key should be backfilled"),
            "legacy-request"
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT submission_attempt FROM tasks WHERE id = 'legacy-task'",
            )
            .fetch_one(&pool)
            .await
            .expect("legacy submission attempt should be normalized"),
            1
        );
        let preserved_rows: (i64, i64, i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT
               (SELECT COUNT(*) FROM projects WHERE id = 'legacy-project'),
               (SELECT COUNT(*) FROM tasks WHERE id = 'legacy-task'),
               (SELECT COUNT(*) FROM assets WHERE id = 'legacy-asset'),
               (SELECT COUNT(*) FROM production_batches WHERE id = 'legacy-batch'),
               (SELECT COUNT(*) FROM production_batch_items WHERE id = 'legacy-item'),
               (SELECT COUNT(*) FROM shots WHERE id = 'legacy-shot'),
               (SELECT COUNT(*) FROM shot_generation_links)",
        )
        .fetch_one(&pool)
        .await
        .expect("post-015 legacy rows should remain readable");
        assert_eq!(preserved_rows, before);
        pool.close().await;
    }

    #[tokio::test]
    async fn migration_019_backfills_both_stages_and_preserves_fk_cascade_behavior() {
        let temporary_directory = tempdir().expect("temporary directory should be created");
        let database_path = temporary_directory.path().join("legacy-018.db");
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&database_path)
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .expect("018 database should connect");

        for migration in [
            include_str!("../../../migrations/001_initial.sql"),
            include_str!("../../../migrations/002_browse_indexes.sql"),
            include_str!("../../../migrations/003_presets.sql"),
            include_str!("../../../migrations/004_video_outputs.sql"),
            include_str!("../../../migrations/005_workflow_runtime_state.sql"),
            include_str!("../../../migrations/006_production_queue.sql"),
            include_str!("../../../migrations/007_production_queue_operations.sql"),
            include_str!("../../../migrations/008_organization.sql"),
            include_str!("../../../migrations/009_prompt_library.sql"),
            include_str!("../../../migrations/010_shot_production.sql"),
            include_str!("../../../migrations/011_asset_video_prompt.sql"),
            include_str!("../../../migrations/012_production_item_review.sql"),
            include_str!("../../../migrations/013_workflow_archive_and_package_metadata.sql"),
            include_str!("../../../migrations/014_workflow_benchmark.sql"),
            include_str!("../../../migrations/015_runtime_provenance.sql"),
            include_str!("../../../migrations/016_generation_telemetry.sql"),
            include_str!("../../../migrations/017_submission_idempotency.sql"),
            include_str!("../../../migrations/018_production_orchestrator.sql"),
        ] {
            sqlx::raw_sql(migration)
                .execute(&pool)
                .await
                .expect("018 migrations should apply");
        }
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&pool)
            .await
            .expect("foreign keys should be enabled");
        sqlx::query(
            "INSERT INTO projects (id, name, root_path, created_at, updated_at)
             VALUES ('migration-project', 'Migration', 'C:/migration', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO prompt_entries
             (id, project_id, kind, name, normalized_name, tags_json, created_at, updated_at)
             VALUES ('migration-entry', 'migration-project', 'prompt', 'Legacy', 'legacy', '[]', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO prompt_versions
             (id, prompt_id, version, text, created_at)
             VALUES ('migration-version', 'migration-entry', 1, 'legacy prompt', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        for (id, name, prompt, entry_id, version_id, ordinal) in [
            (
                "migration-shot-a",
                "Shot A",
                "legacy prompt",
                Some("migration-entry"),
                Some("migration-version"),
                0_i64,
            ),
            ("migration-shot-b", "Shot B", "", None, None, 1_i64),
            (
                "migration-shot-c",
                "Shot C",
                "no provenance",
                None,
                None,
                2_i64,
            ),
        ] {
            sqlx::query(
                "INSERT INTO shots
                 (id, project_id, ordinal, name, prompt_text, prompt_entry_id, prompt_version_id, created_at, updated_at)
                 VALUES (?, 'migration-project', ?, ?, ?, ?, ?, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            )
            .bind(id)
            .bind(ordinal)
            .bind(name)
            .bind(prompt)
            .bind(entry_id)
            .bind(version_id)
            .execute(&pool)
            .await
            .unwrap();
        }

        sqlx::raw_sql(include_str!(
            "../../../migrations/019_shot_stage_prompts.sql"
        ))
        .execute(&pool)
        .await
        .expect("migration 019 should apply to an 018 database");

        let rows: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT shot_id, stage, prompt_entry_id, prompt_version_id
             FROM shot_stage_prompts ORDER BY shot_id, stage",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(rows.len(), 6);
        assert_eq!(
            rows.iter()
                .filter(|row| row.0 == "migration-shot-a")
                .map(|row| (row.1.as_str(), row.2.as_deref(), row.3.as_deref()))
                .collect::<Vec<_>>(),
            vec![
                ("image", Some("migration-entry"), Some("migration-version")),
                ("video", Some("migration-entry"), Some("migration-version")),
            ]
        );
        assert!(rows
            .iter()
            .filter(|row| row.0 == "migration-shot-b")
            .all(|row| row.2.is_none() && row.3.is_none()));

        sqlx::query("DELETE FROM prompt_entries WHERE id = 'migration-entry'")
            .execute(&pool)
            .await
            .unwrap();
        assert!(sqlx::query_as::<_, (Option<String>, Option<String>)>(
            "SELECT prompt_entry_id, prompt_version_id
             FROM shot_stage_prompts WHERE shot_id = 'migration-shot-a' ORDER BY stage",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
        .iter()
        .all(|row| row.0.is_none() && row.1.is_none()));

        sqlx::query("DELETE FROM shots WHERE id = 'migration-shot-c'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM shot_stage_prompts WHERE shot_id = 'migration-shot-c'",
            )
            .fetch_one(&pool)
            .await
            .unwrap(),
            0
        );

        sqlx::raw_sql(include_str!(
            "../../../migrations/020_reference_anchors.sql"
        ))
        .execute(&pool)
        .await
        .expect("migration 020 should apply to a 019 database");
        sqlx::query(
            "INSERT INTO assets
             (id, project_id, type, category, name, original_name, storage_path,
              sha256, mime_type, width, height, file_size, metadata_json, created_at, updated_at)
             VALUES ('migration-anchor-asset', 'migration-project', 'image', 'source_image',
                     'Anchor', 'anchor.png', 'C:/migration/anchor.png', 'sha', 'image/png',
                     1, 1, 1, '{}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO reference_anchors
             (id, project_id, kind, name, normalized_name, description, created_at, updated_at)
             VALUES ('migration-anchor', 'migration-project', 'CHARACTER', 'Anchor', 'anchor', '',
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO reference_anchor_assets
             (anchor_id, asset_id, ordinal, created_at)
             VALUES ('migration-anchor', 'migration-anchor-asset', 0, '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("DELETE FROM assets WHERE id = 'migration-anchor-asset'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM reference_anchor_assets WHERE anchor_id = 'migration-anchor'",
            )
            .fetch_one(&pool)
            .await
            .unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn composition_kind_migration_preserves_entities_images_and_bindings() {
        use sqlx::sqlite::SqliteConnectOptions;
        let dir = tempdir().unwrap();
        let options = SqliteConnectOptions::new()
            .filename(dir.path().join("app.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        let mut old = sqlx::migrate!("./migrations");
        old.migrations = std::borrow::Cow::Owned(
            old.migrations
                .iter()
                .filter(|m| m.version <= 46)
                .cloned()
                .collect(),
        );
        old.run(&pool).await.unwrap();
        for sql in [
            "INSERT INTO projects(id,name,root_path,created_at,updated_at) VALUES ('p1','P','/tmp/p','t','t')",
            "INSERT INTO assets(id,project_id,type,category,name,storage_path,sha256,created_at,updated_at) VALUES ('a1','p1','image','source_image','a.png','a.png','00','t','t')",
            "INSERT INTO shots(id,project_id,name,ordinal,prompt_text,created_at,updated_at) VALUES ('s1','p1','S01',0,'','t','t')",
            "INSERT INTO story_entities(id,project_id,kind,name,cover_asset_id,created_at,updated_at) VALUES ('e1','p1','prop','调阅签','a1','t','t')",
            "INSERT INTO story_entity_images(entity_id,asset_id,ordinal,created_at) VALUES ('e1','a1',0,'t')",
            "INSERT INTO shot_story_entity_bindings(id,project_id,shot_id,entity_id,ordinal,created_at,updated_at) VALUES ('b1','p1','s1','e1',0,'t','t')",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
        }
        assert!(sqlx::query("INSERT INTO story_entities(id,project_id,kind,name,created_at,updated_at) VALUES ('e0','p1','composition','x','t','t')").execute(&pool).await.is_err());
        super::MIGRATOR.run(&pool).await.unwrap();
        let one = |sql: &'static str| {
            let pool = pool.clone();
            async move {
                sqlx::query_scalar::<_, i64>(sql)
                    .fetch_one(&pool)
                    .await
                    .unwrap()
            }
        };
        assert_eq!(one("SELECT COUNT(*) FROM story_entities WHERE id='e1' AND kind='prop' AND cover_asset_id='a1'").await, 1);
        assert_eq!(one("SELECT COUNT(*) FROM story_entity_images").await, 1);
        assert_eq!(
            one("SELECT COUNT(*) FROM shot_story_entity_bindings").await,
            1
        );
        assert_eq!(one("PRAGMA foreign_keys").await, 1);
        assert!(sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(&pool)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(one("SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name IN ('uq_story_entities_project_kind_name','idx_story_entities_project_kind_updated')").await, 2);
        sqlx::query("INSERT INTO story_entities(id,project_id,kind,name,created_at,updated_at) VALUES ('e2','p1','composition','剧情01','t','t')").execute(&pool).await.unwrap();
        assert!(sqlx::query("INSERT INTO story_entities(id,project_id,kind,name,created_at,updated_at) VALUES ('e3','p1','layout','x','t','t')").execute(&pool).await.is_err());
        assert!(sqlx::query("INSERT INTO story_entities(id,project_id,kind,name,created_at,updated_at) VALUES ('e4','p1','composition','剧情01','t','t')").execute(&pool).await.is_err());
        // Cascades still point at the rebuilt table.
        sqlx::query("DELETE FROM story_entities WHERE id='e1'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(one("SELECT COUNT(*) FROM story_entity_images").await, 0);
        assert_eq!(
            one("SELECT COUNT(*) FROM shot_story_entity_bindings").await,
            0
        );
        assert_eq!(one("SELECT COUNT(*) FROM assets").await, 1);
        pool.close().await;
    }

    #[tokio::test]
    async fn composition_usage_migration_keeps_bindings_and_limits_usage() {
        use sqlx::sqlite::SqliteConnectOptions;
        let dir = tempdir().unwrap();
        let options = SqliteConnectOptions::new()
            .filename(dir.path().join("app.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        let mut old = sqlx::migrate!("./migrations");
        old.migrations = std::borrow::Cow::Owned(
            old.migrations
                .iter()
                .filter(|m| m.version <= 47)
                .cloned()
                .collect(),
        );
        old.run(&pool).await.unwrap();
        for sql in [
            "INSERT INTO projects(id,name,root_path,created_at,updated_at) VALUES ('p1','P','/tmp/p','t','t')",
            "INSERT INTO shots(id,project_id,name,ordinal,prompt_text,created_at,updated_at) VALUES ('s1','p1','S01',0,'','t','t')",
            "INSERT INTO story_entities(id,project_id,kind,name,created_at,updated_at) VALUES ('c1','p1','composition','开场','t','t')",
            "INSERT INTO story_entities(id,project_id,kind,name,created_at,updated_at) VALUES ('c2','p1','composition','结尾','t','t')",
            "INSERT INTO story_entities(id,project_id,kind,name,created_at,updated_at) VALUES ('c3','p1','composition','中段','t','t')",
            "INSERT INTO shot_story_entity_bindings(id,project_id,shot_id,entity_id,ordinal,created_at,updated_at) VALUES ('b1','p1','s1','c1',0,'t','t')",
            "INSERT INTO shot_story_entity_bindings(id,project_id,shot_id,entity_id,ordinal,created_at,updated_at) VALUES ('b2','p1','s1','c2',1,'t','t')",
            "INSERT INTO shot_story_entity_bindings(id,project_id,shot_id,entity_id,ordinal,created_at,updated_at) VALUES ('b3','p1','s1','c3',2,'t','t')",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
        }
        super::MIGRATOR.run(&pool).await.unwrap();
        let one = |sql: &'static str| {
            let pool = pool.clone();
            async move {
                sqlx::query_scalar::<_, i64>(sql)
                    .fetch_one(&pool)
                    .await
                    .unwrap()
            }
        };
        assert_eq!(
            one("SELECT COUNT(*) FROM shot_story_entity_bindings WHERE composition_usage IS NULL")
                .await,
            3
        );
        let set = |sql: &'static str| {
            let pool = pool.clone();
            async move { sqlx::query(sql).execute(&pool).await }
        };
        set("UPDATE shot_story_entity_bindings SET composition_usage='opening' WHERE id='b1'")
            .await
            .unwrap();
        set("UPDATE shot_story_entity_bindings SET composition_usage='ending' WHERE id='b2'")
            .await
            .unwrap();
        assert!(set(
            "UPDATE shot_story_entity_bindings SET composition_usage='opening' WHERE id='b3'"
        )
        .await
        .is_err());
        assert!(set(
            "UPDATE shot_story_entity_bindings SET composition_usage='middle' WHERE id='b3'"
        )
        .await
        .is_err());
        assert_eq!(
            one("SELECT COUNT(*) FROM shot_story_entity_bindings").await,
            3
        );
        assert!(sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(&pool)
            .await
            .unwrap()
            .is_empty());
        pool.close().await;
    }

    #[tokio::test]
    async fn prompt_sections_migration_keeps_shots_and_defaults_to_null() {
        use sqlx::sqlite::SqliteConnectOptions;
        let dir = tempdir().unwrap();
        let options = SqliteConnectOptions::new()
            .filename(dir.path().join("app.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        let mut old = sqlx::migrate!("./migrations");
        old.migrations = std::borrow::Cow::Owned(
            old.migrations
                .iter()
                .filter(|m| m.version <= 48)
                .cloned()
                .collect(),
        );
        old.run(&pool).await.unwrap();
        for sql in [
            "INSERT INTO projects(id,name,root_path,created_at,updated_at) VALUES ('p1','P','/tmp/p','t','t')",
            "INSERT INTO shots(id,project_id,name,ordinal,prompt_text,created_at,updated_at) VALUES ('s1','p1','S01',0,'旧提示词','t','t')",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        super::MIGRATOR.run(&pool).await.unwrap();
        let row: (String, Option<String>, Option<String>, Option<String>, Option<String>) =
            sqlx::query_as("SELECT prompt_text, prompt_style, prompt_summary, prompt_soundscape, prompt_music FROM shots WHERE id='s1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(row, ("旧提示词".into(), None, None, None, None));
        pool.close().await;
    }
    #[tokio::test]
    async fn checkpoint_reports_busy_and_snapshot_still_includes_committed_wal() {
        let temp = tempfile::tempdir().unwrap();
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(temp.path().join("source.db"))
            .create_if_missing(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
            .busy_timeout(std::time::Duration::from_millis(20));
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(3)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE evidence(value INTEGER)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO evidence VALUES (1)")
            .execute(&pool)
            .await
            .unwrap();
        super::checkpoint_wal(&pool).await.unwrap();
        let mut reader = pool.begin().await.unwrap();
        let _: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM evidence")
            .fetch_one(&mut *reader)
            .await
            .unwrap();
        sqlx::query("INSERT INTO evidence VALUES (2)")
            .execute(&pool)
            .await
            .unwrap();
        assert!(super::checkpoint_wal(&pool).await.is_err());
        let destination = temp.path().join("snapshot.db");
        super::snapshot_database(&pool, &destination).await.unwrap();
        let copy = sqlx::SqlitePool::connect(&format!("sqlite:{}", destination.display()))
            .await
            .unwrap();
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM evidence")
            .fetch_one(&copy)
            .await
            .unwrap();
        assert_eq!(count, 2);
        reader.rollback().await.unwrap();
        super::checkpoint_wal(&pool).await.unwrap();
        copy.close().await;
        pool.close().await;
    }
    #[cfg(windows)]
    #[test]
    fn migration_path_relocation_handles_windows_casing_without_matching_neighbor_directories() {
        let source = std::path::Path::new("C:/Data");
        let target = std::path::Path::new("D:/Moved");
        assert_eq!(
            super::relocated_live_path("c:/DATA/projects/p", source, target),
            Some(target.join("projects/p"))
        );
        assert!(super::relocated_live_path("C:/Data-other/projects/p", source, target).is_none());
    }
}
