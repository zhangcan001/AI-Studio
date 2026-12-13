use ai_studio_lib::{
    application::{
        ports::{Clock, ShotStageConfigRecord, ShotVideoInputAsset},
        product::{
            creation_facade::{BoardRepository, BoardWriteError, PreparedBoard, PreparedBoardRow},
            selection_ref::ExactGeneratorSelection,
        },
        source_asset_import_service::{SourceAssetImportService, SourceImportOutcome},
    },
    domain::ShotStage,
    infrastructure::{
        database::{
            initialize,
            repositories::{SqliteAssetRepository, SqliteBoardRepository, SqliteProjectRepository},
        },
        filesystem::FileSystemAssetStore,
    },
};
use chrono::{DateTime, Utc};
use sqlx::SqlitePool;
use std::{collections::BTreeMap, io::Cursor, path::Path, sync::Arc};
use tempfile::TempDir;
use uuid::Uuid;

const A: &str = "prj_aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const B: &str = "prj_bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const NOW: &str = "2026-12-13T00:00:00+00:00";

struct Fixed;
impl Clock for Fixed {
    fn now(&self) -> DateTime<Utc> {
        NOW.parse().unwrap()
    }
}

async fn fixture() -> (TempDir, SqlitePool) {
    let dir = tempfile::tempdir().unwrap();
    let pool = initialize(&dir.path().join("only-test.db")).await.unwrap();
    for project in [A, B] {
        let root = dir.path().join(project);
        std::fs::create_dir(&root).unwrap();
        sqlx::query(
            "INSERT INTO projects (id,name,root_path,created_at,updated_at) VALUES (?,?,?,?,?)",
        )
        .bind(project)
        .bind(project)
        .bind(root.to_str().unwrap())
        .bind(NOW)
        .bind(NOW)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query("INSERT INTO workflows (id,name,category,mode,created_at,updated_at) VALUES ('board-wf','Fixture','video','video',?,?)")
        .bind(NOW).bind(NOW).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO workflow_versions (id,workflow_id,version,api_workflow_json,workflow_sha256,created_at) VALUES ('board-ver','board-wf','1','{}','workflow-proof',?)")
        .bind(NOW).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO recipes (id,workflow_version_id,version,schema_version,recipe_yaml,recipe_sha256,created_at) VALUES ('board-recipe','board-ver','1',1,'','recipe-proof',?)")
        .bind(NOW).execute(&pool).await.unwrap();
    (dir, pool)
}

fn images(pool: &SqlitePool) -> SourceAssetImportService {
    SourceAssetImportService::new(
        Arc::new(SqliteProjectRepository::new(pool.clone())),
        Arc::new(FileSystemAssetStore::new()),
        Arc::new(SqliteAssetRepository::new(pool.clone())),
        Arc::new(Fixed),
    )
}
fn png(path: &Path, color: [u8; 3]) {
    let im = image::RgbImage::from_pixel(4, 4, image::Rgb(color));
    let mut buffer = Cursor::new(Vec::new());
    im.write_to(&mut buffer, image::ImageFormat::Png).unwrap();
    std::fs::write(path, buffer.into_inner()).unwrap();
}

#[tokio::test]
async fn digest_reuse_sees_old_assets_and_checks_bytes_never_names() {
    let (dir, pool) = fixture().await;
    let service = images(&pool);
    let first = dir.path().join("first.png");
    png(&first, [9, 8, 7]);
    let renamed = dir.path().join("renamed.png");
    png(&renamed, [9, 8, 7]);
    let outside = dir.path().join("different");
    std::fs::create_dir(&outside).unwrap();
    let same_name = outside.join("first.png");
    png(&same_name, [3, 2, 1]);
    let corrupt = dir.path().join("broken.png");
    std::fs::write(&corrupt, b"not png").unwrap();
    let initial = service
        .import_files_with_reuse(
            A,
            vec![(1, corrupt), (2, first.clone()), (3, renamed.clone())],
            None,
        )
        .await
        .unwrap();
    assert!(matches!(
        initial[0].outcome,
        SourceImportOutcome::Failed { .. }
    ));
    let stored = match &initial[1].outcome {
        SourceImportOutcome::Imported(a) => a.clone(),
        other => panic!("expected import {other:?}"),
    };
    assert!(matches!(&initial[2].outcome,SourceImportOutcome::Reused(a) if a.id==stored.id));
    for n in 0..501 {
        sqlx::query("INSERT INTO assets (id,project_id,type,category,name,storage_path,sha256,mime_type,width,height,file_size,created_at,updated_at)
            VALUES (?,?,'image','source_image','recent','unused.png','unused','image/png',4,4,10,'2050-01-01T00:00:00+00:00','2050-01-01T00:00:00+00:00')")
            .bind(format!("unused-{n}")).bind(A).execute(&pool).await.unwrap();
    }
    let old = service
        .import_files_with_reuse(A, vec![(1, renamed.clone()), (2, same_name)], None)
        .await
        .unwrap();
    assert!(matches!(&old[0].outcome,SourceImportOutcome::Reused(a) if a.id==stored.id));
    assert!(matches!(&old[1].outcome,SourceImportOutcome::Imported(a) if a.id!=stored.id));
    let (a, b) = tokio::join!(
        service.import_files_with_reuse(B, vec![(1, renamed.clone())], None),
        service.import_files_with_reuse(B, vec![(2, first)], None)
    );
    let both = [a.unwrap(), b.unwrap()];
    assert_eq!(both.iter().filter(|x|matches!(&x[0].outcome,SourceImportOutcome::Imported(asset) if asset.project_id==B)).count(),1);
    assert_eq!(both.iter().filter(|x|matches!(&x[0].outcome,SourceImportOutcome::Reused(asset) if asset.project_id==B)).count(),1);
    std::fs::write(&stored.storage_path, b"changed").unwrap();
    let invalid = service
        .import_files_with_reuse(A, vec![(1, renamed)], None)
        .await
        .unwrap();
    assert!(matches!(
        &invalid[0].outcome,
        SourceImportOutcome::Failed {
            code: "SOURCE_REUSE_CONFLICT",
            ..
        }
    ));
}

fn board(project: &str, count: usize, label: &str) -> PreparedBoard {
    let selection = ExactGeneratorSelection {
        workflow_version_id: "board-ver".into(),
        recipe_id: "board-recipe".into(),
    };
    let rows = (0..count)
        .map(|i| PreparedBoardRow {
            name: format!("{label} {i}"),
            prompt: format!("Synthetic prompt {i}"),
            inputs: vec![],
            config: ShotStageConfigRecord {
                shot_id: format!("sht_{}", Uuid::new_v4()),
                stage: ShotStage::Video,
                workflow_version_id: selection.workflow_version_id.clone(),
                recipe_id: selection.recipe_id.clone(),
                scalar_values: serde_json::json!({}),
                updated_at: Fixed.now(),
            },
        })
        .collect();
    PreparedBoard {
        project_id: project.into(),
        operation_id: format!("bdo_{}", Uuid::new_v4()),
        request_hash: format!("fixture-{label}"),
        selection,
        workflow_sha256: "workflow-proof".into(),
        recipe_sha256: "recipe-proof".into(),
        assets: BTreeMap::new(),
        rows,
    }
}
async fn count(pool: &SqlitePool, query: &str) -> i64 {
    sqlx::query_scalar(query).fetch_one(pool).await.unwrap()
}

#[tokio::test]
async fn board_commits_bounded_rows_atomically_and_reuses_original_receipt() {
    let (dir, pool) = fixture().await;
    let repo = SqliteBoardRepository::new(pool.clone());
    let file = dir.path().join("ref.png");
    png(&file, [12, 34, 56]);
    let source = images(&pool)
        .import_files_with_reuse(A, vec![(1, file)], None)
        .await
        .unwrap();
    let asset = match &source[0].outcome {
        SourceImportOutcome::Imported(a) => a,
        other => panic!("{other:?}"),
    };
    let mut one = board(A, 1, "one");
    one.rows[0].inputs.push(ShotVideoInputAsset {
        input_key: "first_frame".into(),
        ordinal: 0,
        asset_id: asset.id.to_string(),
    });
    one.assets
        .insert(asset.id.to_string(), (asset.sha256.clone(), "image".into()));
    let (first, second) = tokio::join!(repo.commit(&one), repo.commit(&one));
    let first = first.unwrap();
    assert_eq!(first, second.unwrap());
    assert_eq!(
        repo.lookup(A, &one.operation_id, Some(&one.request_hash))
            .await
            .unwrap(),
        Some(first)
    );
    assert!(matches!(
        repo.lookup(B, &one.operation_id, None).await,
        Err(BoardWriteError::Conflict)
    ));
    assert!(matches!(
        repo.lookup(A, &one.operation_id, Some("different")).await,
        Err(BoardWriteError::Conflict)
    ));
    assert_eq!(
        count(&pool, "SELECT count(*) FROM shot_video_input_assets").await,
        1
    );

    for n in [50, 500] {
        let requested = board(A, n, &format!("size {n}"));
        let receipt = repo.commit(&requested).await.unwrap();
        assert_eq!(
            receipt.shot_ids,
            requested
                .rows
                .iter()
                .map(|r| r.config.shot_id.clone())
                .collect::<Vec<_>>()
        );
    }
    assert_eq!(count(&pool, "SELECT count(*) FROM shots").await, 551);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM shot_stage_prompts").await,
        551
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM shot_stage_configs").await,
        551
    );

    let page = repo.recent(A, None, 2).await.unwrap();
    assert_eq!(page.items.len(), 2);
    assert_eq!(
        repo.recent(A, page.next_cursor.as_deref(), 2)
            .await
            .unwrap()
            .items
            .len(),
        1
    );

    sqlx::query("CREATE TRIGGER board_fixture_midpoint BEFORE INSERT ON shots WHEN NEW.name='blocked failure'
        BEGIN SELECT RAISE(ABORT,'controlled test failure'); END").execute(&pool).await.unwrap();
    let mut broken = board(A, 3, "rollback");
    broken.rows[1].name = "blocked failure".into();
    assert!(repo.commit(&broken).await.is_err());
    assert_eq!(
        repo.lookup(A, &broken.operation_id, None).await.unwrap(),
        None
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM shots WHERE name LIKE 'rollback%'"
        )
        .await,
        0
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM assets").await, 1);
    assert_eq!(count(&pool, "SELECT count(*) FROM tasks").await, 0);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM production_batches").await,
        0
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM folder_batch_import_operations WHERE source='folder'"
        )
        .await,
        0
    );
}

#[tokio::test]
async fn integrity_media_pages_never_include_other_projects_or_paths() {
    use ai_studio_lib::{
        application::project_integrity_service::{project_integrity_page, IntegrityQuery},
        infrastructure::database::repositories::SqliteProjectIntegrityRepository,
    };
    let (dir, pool) = fixture().await;
    let rep = SqliteProjectIntegrityRepository::new(pool.clone());
    let existing = dir.path().join(A).join("ok.png");
    png(&existing, [9, 8, 7]);
    let missing = dir.path().join(A).join("read-only-missing.png");
    let foreign = dir.path().join(B).join("outside.png");
    png(&foreign, [3, 5, 6]);
    for (id, project, path) in [
        ("asset-0-good", A, &existing),
        ("asset-1-missing", A, &missing),
        ("asset-2-outside", A, &foreign),
        ("asset-3-private", B, &foreign),
    ] {
        sqlx::query("INSERT INTO assets (id,project_id,type,name,storage_path,sha256,created_at,updated_at) VALUES (?,?,'image','media',?,'proof',?,?)")
            .bind(id).bind(project).bind(path.to_str().unwrap()).bind(NOW).bind(NOW)
            .execute(&pool).await.unwrap();
    }
    let req = |project: &str, cursor: Option<String>| IntegrityQuery {
        project_id: project.to_owned(),
        kind: Some("ASSET_FILE".into()),
        cursor,
        limit: Some(1),
    };
    let page = project_integrity_page(&rep, req(A, None)).await.unwrap();
    assert!(page.items.is_empty());
    assert!(page.next_cursor.is_some());
    assert!(
        project_integrity_page(&rep, req(B, page.next_cursor.clone()))
            .await
            .is_err()
    );
    let page = project_integrity_page(&rep, req(A, page.next_cursor))
        .await
        .unwrap();
    assert_eq!(page.items[0].kind, "ASSET_FILE_MISSING");
    assert_eq!(page.items[0].record_id, "asset-1-missing");
    let page = project_integrity_page(&rep, req(A, page.next_cursor))
        .await
        .unwrap();
    assert_eq!(page.items[0].kind, "ASSET_FILE_UNSAFE");
    assert_eq!(page.items[0].record_id, "asset-2-outside");
    let json = serde_json::to_string(&page).unwrap();
    assert!(!json.contains("outside.png"));
    assert!(!json.contains("asset-3-private"));
    assert!(page.next_cursor.is_none());
}

#[tokio::test]
async fn closing_unconfirmed_board_is_atomic_with_a_late_commit() {
    let (_dir, pool) = fixture().await;
    let repo = SqliteBoardRepository::new(pool.clone());
    let committed = board(A, 1, "already committed");
    let prior = repo.commit(&committed).await.unwrap();
    assert_eq!(
        repo.close_uncommitted(A, &committed.operation_id)
            .await
            .unwrap(),
        Some(prior)
    );
    let closed = board(A, 1, "after restart");
    assert_eq!(
        repo.close_uncommitted(A, &closed.operation_id)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        repo.close_uncommitted(A, &closed.operation_id)
            .await
            .unwrap(),
        None
    );
    assert!(matches!(
        repo.close_uncommitted(B, &closed.operation_id).await,
        Err(BoardWriteError::Conflict)
    ));
    let reopened = SqliteBoardRepository::new(pool.clone());
    assert_eq!(
        reopened
            .lookup(A, &closed.operation_id, None)
            .await
            .unwrap(),
        None
    );
    assert!(matches!(
        reopened.commit(&closed).await,
        Err(BoardWriteError::Conflict)
    ));
    let resumed = board(A, 1, "valid new operation");
    assert_eq!(reopened.commit(&resumed).await.unwrap().shot_ids.len(), 1);
    let race = board(A, 1, "simultaneous");
    let (a, b) = tokio::join!(
        reopened.commit(&race),
        repo.close_uncommitted(A, &race.operation_id)
    );
    match (a, b) {
        (Ok(write), Ok(Some(read))) => assert_eq!(write, read),
        (Err(BoardWriteError::Conflict), Ok(None)) => assert!(repo
            .lookup(A, &race.operation_id, None)
            .await
            .unwrap()
            .is_none()),
        unexpected => {
            panic!("a successful close and a new write cannot both happen: {unexpected:?}")
        }
    }
    assert_eq!(count(&pool, "SELECT count(*) FROM tasks").await, 0);
}
