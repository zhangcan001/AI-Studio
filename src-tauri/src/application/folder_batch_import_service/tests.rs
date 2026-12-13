#[test]
fn manifest_errors_name_the_offending_field_and_position() {
    let missing = parse_manifest(br#"{"format":"ai-studio-shot-batch","version":1,"name":"x",
"defaults":{"durationSeconds":8,"aspectRatio":"16:9","resolutionPreset":"0.98"},"characters":[],"shots":[],"queue":{"create":false,"autoStart":false}}"#)
                .err()
                .unwrap();
    assert_eq!(missing.code, "INVALID_MANIFEST");
    assert!(
        missing
            .message
            .starts_with("清单缺少必填字段 generators（第 2 行"),
        "{}",
        missing.message
    );
    let unknown = parse_manifest(br#"{"format":"ai-studio-shot-batch","bogusField":1}"#)
        .err()
        .unwrap();
    assert!(
        unknown
            .message
            .starts_with("清单含未知字段 bogusField（第 1 行"),
        "{}",
        unknown.message
    );
    let syntax = parse_manifest(b"{").err().unwrap();
    assert!(
        syntax.message.starts_with("清单不是有效的 JSON"),
        "{}",
        syntax.message
    );
}
use super::*;
fn multi_image_definition(key: &str) -> crate::application::ports::GenerationDefinition {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("runtime_packages/minimax_h3_reference_video_quality_2_2_0");
    let mut recipe: serde_json::Value =
        yaml_serde::from_str(&std::fs::read_to_string(path.join("recipe.yaml")).unwrap()).unwrap();
    let inputs = recipe["inputs"].as_object_mut().unwrap();
    inputs.remove("reference_videos");
    inputs.remove("reference_audios");
    let mut images = inputs.remove("reference_images").unwrap();
    images["min_items"] = 1.into();
    images["max_items"] = 8.into();
    inputs.insert(key.into(), images);
    recipe["bindings"]
        .as_array_mut()
        .unwrap()
        .retain_mut(|binding| match binding["source"].as_str().unwrap() {
            "reference_videos" | "reference_audios" => false,
            "reference_images" => {
                binding["source"] = key.into();
                binding["item"].as_u64().is_some_and(|item| item < 8)
            }
            _ => true,
        });
    let yaml = yaml_serde::to_string(&recipe).unwrap();
    let workflow = std::fs::read(path.join("workflow_api.json")).unwrap();
    crate::application::ports::GenerationDefinition {
        workflow_id: "wfl_custom_multi_image".into(),
        workflow_version_id: "multi-image-version".into(),
        recipe_id: recipe["id"].as_str().unwrap().into(),
        workflow_version: "1.0.0".into(),
        workflow_sha256: sha(&workflow),
        recipe_version: "1.0.0".into(),
        recipe_sha256: sha(yaml.as_bytes()),
        package_name: None,
        package_source_path: None,
        workflow_json: serde_json::from_slice(&workflow).unwrap(),
        recipe_yaml: yaml,
    }
}
#[test]
fn default_multi_image_reference_compiles_and_checks_bounds() {
    let row = normalize(&manifest(), None, &[]).remove(1);
    for key in ["reference_images", "pictures"] {
        let definition = multi_image_definition(key);
        let references: Vec<_> = (0..6).map(|i| format!("images/{i}.png")).collect();
        if key != "reference_images" {
            // Import persistence uses the formal reference_images slot.
            assert_eq!(
                validate_definition(&row, &definition, &references)
                    .unwrap_err()
                    .code,
                "MODE_MISMATCH"
            );
            continue;
        }
        validate_definition(&row, &definition, &references).unwrap();
        assert!(validate_definition(&row, &definition, &[]).is_err());
        let excess = vec!["images/a.png".into(); 9];
        assert!(validate_definition(&row, &definition, &excess).is_err());
        let image_row = normalize(&manifest(), None, &[]).remove(0);
        assert_eq!(
            validate_definition(&image_row, &definition, &references)
                .unwrap_err()
                .code,
            "MODE_MISMATCH"
        );
    }
}
#[test]
fn r46_duplicate_entity_paths_and_duplicate_shot_bindings_fail_before_writes() {
    let mut value = serde_json::to_value(manifest()).unwrap();
    value["shots"][0]["characters"] = serde_json::json!(["Alice", "Alice"]);
    assert_eq!(
        parse_manifest(&serde_json::to_vec(&value).unwrap())
            .unwrap_err()
            .code,
        "INVALID_MANIFEST"
    );
    value["shots"][0]["characters"] = serde_json::json!([]);
    value["characters"] =
        serde_json::json!([{"name":"Alice", "images":["images/a.png","images/a.png"]}]);
    assert_eq!(
        parse_manifest(&serde_json::to_vec(&value).unwrap())
            .unwrap_err()
            .code,
        "INVALID_MANIFEST"
    );
}
fn manifest() -> Manifest {
    parse_manifest(br#"{"format":"ai-studio-shot-batch","version":1,"name":"test","generators":{"firstLast":{"workflowVersionId":"wv","recipeId":"recipe"},"reference":{"workflowVersionId":"ref","recipeId":"recipe"}},"defaults":{"durationSeconds":5,"aspectRatio":"16:9","resolutionPreset":"0.98"},"shots":[{"prompt":"open door","mode":"firstLast","firstFrame":"images/a.png","lastFrame":"images/b.png"},{"prompt":"@Alice turn","mode":"reference","references":["images/c.png"],"aspectRatio":"9:16"}]}"#).unwrap()
}
#[test]
fn normalizes_independent_slots_order_defaults_and_stable_missing_ids() {
    let m = manifest();
    let rows = normalize(&m, None, &[]);
    assert!(rows.iter().all(|r| r.errors.is_empty()));
    assert_eq!((rows[0].width, rows[0].height), (1344, 768));
    assert_eq!((rows[1].width, rows[1].height), (768, 1344));
    assert_ne!(rows[0].first_frame, rows[0].last_frame);
    assert_ne!(rows[0].row_key, rows[1].row_key);
    assert_eq!(
        rows[0].row_key,
        normalize(&m, Some(" copy"), &[])[0].row_key
    );
}
#[test]
fn folder_prompt_accepts_8000_unicode_scalars_and_rejects_8001() {
    let mut manifest = manifest();
    let prompt = "镜🎬".repeat(4_000);
    manifest.shots[0].prompt = prompt.clone();
    let rows = normalize(&manifest, None, &[]);
    assert!(rows[0].errors.is_empty());
    assert_eq!(rows[0].prompt, prompt);

    manifest.shots[0].prompt.push('尾');
    let rows = normalize(&manifest, None, &[]);
    assert_eq!(rows[0].errors.len(), 1);
    assert_eq!(rows[0].errors[0].code, "INVALID_MANIFEST");
    assert_eq!(rows[0].errors[0].message, "提示词应为 1–8000 字");
}
#[test]
fn rejects_unknown_schema_versions_duplicate_ids_and_entities() {
    let mut value = serde_json::to_value(manifest()).unwrap();
    value["unknown"] = true.into();
    assert!(parse_manifest(&serde_json::to_vec(&value).unwrap()).is_err());
    value.as_object_mut().unwrap().remove("unknown");
    value["version"] = 2.into();
    assert!(parse_manifest(&serde_json::to_vec(&value).unwrap()).is_err());
    value["version"] = 1.into();
    value["shots"][0]["id"] = "same".into();
    value["shots"][1]["id"] = "same".into();
    assert!(parse_manifest(&serde_json::to_vec(&value).unwrap()).is_err());
    assert_eq!(
        parse_manifest(&vec![0; MAX_MANIFEST_BYTES as usize + 1])
            .unwrap_err()
            .code,
        "SCAN_LIMIT_EXCEEDED"
    );
}
#[test]
fn blocks_mixed_modes_bad_paths_and_resolution_conflicts() {
    let mut m = manifest();
    m.shots[0].prompt = "@Alice".into();
    assert!(!normalize(&m, None, &[])[0].errors.is_empty());
    m = manifest();
    m.shots[0].first_frame = None;
    assert!(!normalize(&m, None, &[])[0].errors.is_empty());
    m = manifest();
    m.shots[0].width = Some(1280);
    m.shots[0].height = Some(720);
    let invalid = &normalize(&m, None, &[])[0];
    assert!(invalid
        .errors
        .iter()
        .any(|e| e.code == "RESOLUTION_UNSUPPORTED"));
    assert_eq!((invalid.width, invalid.height), (0, 0));
    assert_eq!(
        invalid
            .errors
            .iter()
            .filter(|e| e.code == "RESOLUTION_UNSUPPORTED")
            .count(),
        1
    );
    for p in [
        "../x.png",
        "/x.png",
        "C:/x.png",
        "a\\x.png",
        "a/../x.png",
        "a//b.png",
        "a\0.png",
        "a:stream",
    ] {
        assert!(!safe_relative_path(p), "{p:?}");
    }
}
#[test]
fn manifest_accepts_h3_writer_sections_and_aliases() {
    let shot: super::ManifestShot = serde_json::from_value(serde_json::json!({
        "description": "@A walks.",
        "style": "Warm lamplight.",
        "summary": "@A walks home.",
        "soundscape": "Rain.",
        "music": "N/A"
    }))
    .unwrap();
    assert_eq!(shot.prompt, "@A walks.");
    assert_eq!(shot.style.as_deref(), Some("Warm lamplight."));
    assert_eq!(shot.music.as_deref(), Some("N/A"));
    let old: super::ManifestShot =
        serde_json::from_value(serde_json::json!({ "prompt": "旧写法" })).unwrap();
    assert!(old.style.is_none() && old.summary.is_none());
    let entity: super::ManifestEntity = serde_json::from_value(serde_json::json!({
        "name": "A", "appearanceEn": "a tall man", "images": []
    }))
    .unwrap();
    assert_eq!(entity.description.as_deref(), Some("a tall man"));
}

#[test]
fn bounds_and_duplicate_names_require_formal_suffix_revalidation() {
    let mut m = manifest();
    m.shots[0].duration_seconds = Some(0);
    assert!(normalize(&m, None, &[])[0]
        .errors
        .iter()
        .any(|e| e.code == "DURATION_OUT_OF_RANGE"));
    for duration in [12, 16] {
        m.shots[0].duration_seconds = Some(duration);
        let row = &normalize(&m, None, &[])[0];
        assert!(row.errors.iter().any(|e| e.code == "DURATION_TOO_LONG"
            && e.message.contains("镜头时长最长 11 秒（显存限制）")));
    }
    for duration in [1, 11] {
        m.shots[0].duration_seconds = Some(duration);
        assert!(!normalize(&m, None, &[])[0]
            .errors
            .iter()
            .any(|e| { e.code == "DURATION_OUT_OF_RANGE" || e.code == "DURATION_TOO_LONG" }));
    }
    assert!(normalize(&m, None, &["TEST S01".into()])[0]
        .errors
        .iter()
        .any(|e| e.code == "DUPLICATE_SHOT_NAME"));
    assert!(normalize(&m, Some(" copy"), &["test S01".into()])[0]
        .errors
        .is_empty());
}
#[test]
fn shares_exact_entity_fixtures_with_frontend_and_rejects_other_project() {
    use crate::domain::story_entity::{StoryEntity, StoryEntityKind};
    let cases: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../src/features/shots/__fixtures__/folderEntityMentions.json"
    )))
    .unwrap();
    for case in cases.as_array().unwrap() {
        let entities: Vec<_> = case["names"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, n)| StoryEntity {
                id: format!("entity-{i}"),
                project_id: "project".into(),
                name: n.as_str().unwrap().into(),
                kind: StoryEntityKind::Character,
                description: String::new(),
                cover_asset_id: None,
                image_asset_ids: vec![],
                created_at: String::new(),
                updated_at: String::new(),
            })
            .collect();
        let found = crate::application::shot_video_input_service::explicit_entity_mentions(
            case["prompt"].as_str().unwrap(),
            "project",
            &entities,
        );
        if case["expected"].is_null() {
            assert!(found.is_err());
        } else {
            let actual: Vec<_> = found.unwrap().iter().map(|e| e.name.as_str()).collect();
            assert_eq!(serde_json::to_value(actual).unwrap(), case["expected"]);
        }
        if case["prompt"].as_str().unwrap().contains('@') {
            assert!(
                crate::application::shot_video_input_service::explicit_entity_mentions(
                    case["prompt"].as_str().unwrap(),
                    "other",
                    &entities
                )
                .is_err()
            );
        }
    }
}
#[test]
fn folder_scan_has_separate_budgets_and_cannot_open_traversal() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for i in 0..501 {
        std::fs::write(root.join(format!("{i}.png")), b"fixture").unwrap();
    }
    assert_eq!(
        crate::application::source_asset_import_service::scan_import_folder(root)
            .unwrap()
            .len(),
        501
    );
    assert!(
        crate::application::source_asset_import_service::open_import_file(root, "../other.png")
            .is_err()
    );
    std::fs::create_dir_all(root.join("a/b/c/d/e")).unwrap();
    assert!(crate::application::source_asset_import_service::scan_import_folder(root).is_err());
}
struct PreviewClock;
impl crate::application::ports::Clock for PreviewClock {
    fn now(&self) -> chrono::DateTime<chrono::Utc> {
        chrono::Utc::now()
    }
}
struct PreviewDefinitions(Vec<crate::application::ports::GenerationDefinition>);
#[async_trait::async_trait]
impl crate::application::ports::GenerationDefinitionRepository for PreviewDefinitions {
    async fn resolve_superseded_pair(
        &self,
        version: &str,
        recipe: &str,
    ) -> Result<
        Option<crate::application::ports::SupersededGenerationPair>,
        crate::application::ports::RepositoryError,
    > {
        // Mirrors the built-in Veda 1.1.0 pins carried by older packages.
        if ![
            (SUPERSEDED_VEDA_VERSION, SUPERSEDED_VEDA_RECIPE),
            (SUPERSEDED_VEDA_V1_2_VERSION, SUPERSEDED_VEDA_V1_2_RECIPE),
        ]
        .contains(&(version, recipe))
        {
            return Ok(None);
        }
        Ok(self
            .0
            .iter()
            .find(|d| d.workflow_version_id == "ref-version")
            .map(|d| crate::application::ports::SupersededGenerationPair {
                workflow_version_id: d.workflow_version_id.clone(),
                recipe_id: d.recipe_id.clone(),
                workflow_name: "Veda".into(),
                current_version: "1.3.0".into(),
            }))
    }
    async fn find(
        &self,
        version: &str,
        recipe: &str,
    ) -> Result<
        Option<crate::application::ports::GenerationDefinition>,
        crate::application::ports::RepositoryError,
    > {
        Ok(self
            .0
            .iter()
            .find(|d| d.workflow_version_id == version && d.recipe_id == recipe)
            .cloned())
    }
    async fn list_available(
        &self,
    ) -> Result<
        Vec<crate::application::ports::AvailableGenerationDefinition>,
        crate::application::ports::RepositoryError,
    > {
        Ok(self
            .0
            .iter()
            .map(
                |d| crate::application::ports::AvailableGenerationDefinition {
                    workflow_id: d.workflow_id.clone(),
                    workflow_version_id: d.workflow_version_id.clone(),
                    recipe_id: d.recipe_id.clone(),
                    recipe_version: d.recipe_version.clone(),
                    name: d.workflow_id.clone(),
                    category: "video".into(),
                    mode: "video".into(),
                    recipe_yaml: d.recipe_yaml.clone(),
                },
            )
            .collect())
    }
}
struct PreviewAdmission;
#[async_trait::async_trait]
impl crate::application::generation_service::NewGenerationAdmission for PreviewAdmission {
    async fn is_available_for_new_generation(
        &self,
        _: &str,
        _: &str,
    ) -> Result<bool, crate::application::ports::RepositoryError> {
        Ok(true)
    }
}
const TEST_PROJECT: &str = "prj_00000000-0000-4000-8000-000000000001";
struct PreviewFixture {
    start: Arc<CountStart>,
    _temp: tempfile::TempDir,
    root: std::path::PathBuf,
    pool: sqlx::SqlitePool,
    service: FolderBatchImportService,
}
async fn preview_fixture() -> PreviewFixture {
    use crate::infrastructure::database::repositories::story_entity::SqliteStoryEntityRepository;
    use crate::infrastructure::database::{
        SqliteAssetRepository, SqliteProjectRepository, SqliteShotRepository,
    };
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("sample");
    std::fs::create_dir_all(root.join("images")).unwrap();
    let pool = crate::infrastructure::database::initialize(&temp.path().join("test.db"))
        .await
        .unwrap();
    sqlx::query("INSERT INTO projects(id,name,root_path,created_at,updated_at) VALUES ('prj_00000000-0000-4000-8000-000000000001','Import test',?,'2026-10-21T00:00:00Z','2026-10-21T00:00:00Z')")
                .bind(temp.path().join("project").to_string_lossy().to_string()).execute(&pool).await.unwrap();
    let mut definitions = Vec::new();
    let mut m = manifest();
    for (mode, package, version, workflow_id) in [
        (
            Mode::FirstLast,
            "minimax_h3_fl2va_first_last_quality_2_2_0",
            "first-version",
            "wfl_minimax_h3_fl2va_first_last_quality",
        ),
        (
            Mode::Reference,
            "minimax_h3_reference_video_quality_2_2_0",
            "ref-version",
            "wfl_minimax_h3_reference_video_quality",
        ),
        (
            Mode::Image,
            "minimax_h3_fl2va_i2v_quality_2_2_0",
            "image-version",
            "wfl_minimax_h3_fl2va_i2v_quality",
        ),
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("runtime_packages")
            .join(package);
        let yaml = std::fs::read_to_string(path.join("recipe.yaml")).unwrap();
        let workflow = std::fs::read(path.join("workflow_api.json")).unwrap();
        let recipe = crate::compiler::RecipeParser::parse(&yaml).unwrap();
        m.generators.insert(
            mode,
            Generator {
                workflow_version_id: version.into(),
                recipe_id: recipe.id.clone(),
            },
        );
        definitions.push(crate::application::ports::GenerationDefinition {
            workflow_id: workflow_id.into(),
            workflow_version_id: version.into(),
            recipe_id: recipe.id,
            workflow_version: "2.2.0".into(),
            workflow_sha256: sha(&workflow),
            recipe_version: "2.2.0".into(),
            recipe_sha256: sha(yaml.as_bytes()),
            package_name: None,
            package_source_path: None,
            workflow_json: serde_json::from_slice(&workflow).unwrap(),
            recipe_yaml: yaml,
        });
    }
    for d in &definitions {
        sqlx::query("INSERT INTO workflows(id,name,category,mode,created_at,updated_at) VALUES (?,?,'video','video',?,?)").bind(&d.workflow_id).bind(&d.workflow_id).bind(chrono::Utc::now().to_rfc3339()).bind(chrono::Utc::now().to_rfc3339()).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO workflow_versions(id,workflow_id,version,api_workflow_json,workflow_sha256,created_at) VALUES (?,?,?,?,?,?)").bind(&d.workflow_version_id).bind(&d.workflow_id).bind(&d.workflow_version).bind(d.workflow_json.to_string()).bind(&d.workflow_sha256).bind(chrono::Utc::now().to_rfc3339()).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO recipes(id,workflow_version_id,version,schema_version,recipe_yaml,recipe_sha256,created_at) VALUES (?,?,?,1,?,?,?)").bind(&d.recipe_id).bind(&d.workflow_version_id).bind(&d.recipe_version).bind(&d.recipe_yaml).bind(&d.recipe_sha256).bind(chrono::Utc::now().to_rfc3339()).execute(&pool).await.unwrap();
    }
    m.characters.push(ManifestEntity {
        name: "Alice".into(),
        kind: None,
        description: None,
        images: vec!["images/alice.png".into()],
        cover: None,
    });
    let mut png = Vec::new();
    image::DynamicImage::new_rgb8(32, 32)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    for name in ["a.png", "b.png", "c.png", "alice.png"] {
        std::fs::write(root.join("images").join(name), &png).unwrap();
    }
    std::fs::write(root.join("manifest.json"), serde_json::to_vec(&m).unwrap()).unwrap();
    let definitions = Arc::new(PreviewDefinitions(definitions));
    let entity_service = Arc::new(StoryEntityService::new(Arc::new(
        SqliteStoryEntityRepository::new(pool.clone()),
    )));
    let start = Arc::new(CountStart::default());
    let commits = commit_services(
        &pool,
        definitions.clone(),
        entity_service.clone(),
        start.clone(),
    );
    let service = FolderBatchImportService::new(
                definitions,
                Arc::new(PreviewAdmission),
                Arc::new(SqliteShotRepository::new(pool.clone())),
                entity_service,
                Arc::new(SqliteAssetRepository::new(pool.clone())),
                Arc::new(SqliteProjectRepository::new(pool.clone())),
                Arc::new(PreviewClock),
            )
            .with_journal(Arc::new(crate::infrastructure::database::repositories::folder_import_journal::SqliteFolderImportJournal(pool.clone())))
            .with_commit_services(commits);
    PreviewFixture {
        start,
        _temp: temp,
        root,
        pool,
        service,
    }
}
#[tokio::test]
async fn folder_preview_rejects_mislabeled_reference_media_before_writes() {
    let fixture = preview_fixture().await;
    let path = fixture.root.join("manifest.json");
    let mut manifest = parse_manifest(&std::fs::read(&path).unwrap()).unwrap();
    let reference = &mut manifest.shots[1];
    reference.reference_videos = vec!["clip.mp4".into()];
    reference.reference_audios = vec!["line.wav".into()];
    std::fs::write(fixture.root.join("clip.mp4"), b"this is a text file").unwrap();
    std::fs::write(fixture.root.join("line.wav"), b"RIFF\x04\x00\x00\x00WAVE").unwrap();
    std::fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();

    let view = fixture
        .service
        .pick(TEST_PROJECT, fixture.root.clone())
        .await
        .unwrap();
    assert_eq!(view.valid_count, 1, "{:?}", view.rows);
    for code in ["VIDEO_INVALID", "AUDIO_INVALID"] {
        assert!(view.rows[1].errors.iter().any(|issue| issue.code == code));
    }
    assert_eq!(count(&fixture.pool, "assets").await, 0);
    fixture.pool.close().await;
}

#[tokio::test]
async fn previews_real_folder_and_formal_recipe_without_any_writes() {
    let fixture = preview_fixture().await;
    let view = fixture
        .service
        .pick(
            "prj_00000000-0000-4000-8000-000000000001",
            fixture.root.clone(),
        )
        .await
        .unwrap();
    assert_eq!(
        (view.shot_count, view.valid_count, view.error_count),
        (2, 2, 0),
        "{:?}",
        view.rows
    );
    assert_eq!(view.rows[1].reference_count, 2);
    assert_eq!(view.characters[0].action, "create");
    assert!(!serde_json::to_string(&view)
        .unwrap()
        .contains(&fixture.root.to_string_lossy().to_string()));
    for table in [
        "shots",
        "tasks",
        "production_batches",
        "shot_generation_links",
        "assets",
        "story_entities",
    ] {
        let count: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
            .fetch_one(&fixture.pool)
            .await
            .unwrap();
        assert_eq!(count, 0, "{table}");
    }
    fixture.pool.close().await;
}
const SUPERSEDED_VEDA_VERSION: &str = "wfv_e087c778-e559-490b-a0aa-90b8210e6d86";
const SUPERSEDED_VEDA_RECIPE: &str = "rcp_54473f3e-2831-4011-afa0-cbb2a2754da2";
const SUPERSEDED_VEDA_V1_2_VERSION: &str = "wfv_ca037b72-864a-4863-95cf-62d2bc819ebb";
const SUPERSEDED_VEDA_V1_2_RECIPE: &str = "rcp_d3ee526b-3341-4409-b8cb-083fa27f1eb6";
#[test]
fn expression_test_v0_2_manifest_parses_with_its_pinned_generator() {
    let m = parse_manifest(r#"{"format":"ai-studio-shot-batch","version":1,"name":"第一集｜人物表情测试V0.2","generators":{"reference":{"workflowVersionId":"wfv_e087c778-e559-490b-a0aa-90b8210e6d86","recipeId":"rcp_54473f3e-2831-4011-afa0-cbb2a2754da2"}},"defaults":{"durationSeconds":8,"aspectRatio":"16:9","resolutionPreset":"0.98"},"characters":[{"name":"沈簿","kind":"character","images":["images/人物/沈簿.png"],"cover":"images/人物/沈簿.png","appearanceEn":"A lean middle-aged man."},{"name":"躲手与收手","kind":"composition","images":["images/构图/躲手与收手.png"],"cover":"images/构图/躲手与收手.png"}],"shots":[{"id":"E01-023","name":"E01-023 躲手与收手 表情测试V0.2","mode":"reference","durationSeconds":8,"references":["images/构图/躲手与收手.png","images/人物/沈簿.png"],"openingComposition":"躲手与收手","style":"natural","summary":"@沈簿 withdraws.","description":"[Shot 1] Positioned as in @躲手与收手, @沈簿 withdraws his hand.","soundscape":"Uneven breathing.","music":"N/A"}],"queue":{"create":false,"name":"第一集人物表情测试V0.2","autoStart":false}}"#.as_bytes()).unwrap();
    let g = &m.generators[&Mode::Reference];
    assert_eq!(
        (g.workflow_version_id.as_str(), g.recipe_id.as_str()),
        (SUPERSEDED_VEDA_VERSION, SUPERSEDED_VEDA_RECIPE)
    );
}
#[tokio::test]
async fn superseded_builtin_pin_follows_current_version_with_a_warning() {
    let f = preview_fixture().await;
    let path = f.root.join("manifest.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    value["generators"]["reference"] = serde_json::json!({
        "workflowVersionId": SUPERSEDED_VEDA_VERSION,
        "recipeId": SUPERSEDED_VEDA_RECIPE
    });
    std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!((p.valid_count, p.error_count), (2, 0), "{:?}", p.rows);
    let warning = "导入包指定的工作流「Veda」版本已更新，已改用最新版本 1.3.0";
    assert_eq!(
        p.warnings.iter().filter(|w| *w == warning).count(),
        1,
        "{:?}",
        p.warnings
    );
    let r = f.service.commit(request(&p, false)).await.unwrap();
    assert_eq!(r.outcome, "completed", "{r:?}");
    let pinned: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT workflow_version_id FROM shot_stage_configs WHERE shot_id = ?",
    )
    .bind(&r.created_shot_ids[1])
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(pinned, vec!["ref-version".to_string()]);
    f.pool.close().await;
}
#[tokio::test]
async fn superseded_v1_2_pin_follows_current_1_3_0_with_a_warning() {
    let f = preview_fixture().await;
    let path = f.root.join("manifest.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    value["generators"]["reference"] = serde_json::json!({
        "workflowVersionId": SUPERSEDED_VEDA_V1_2_VERSION,
        "recipeId": SUPERSEDED_VEDA_V1_2_RECIPE
    });
    std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!((p.valid_count, p.error_count), (2, 0), "{:?}", p.rows);
    let warning = "导入包指定的工作流「Veda」版本已更新，已改用最新版本 1.3.0";
    assert_eq!(
        p.warnings.iter().filter(|w| *w == warning).count(),
        1,
        "{:?}",
        p.warnings
    );
    let r = f.service.commit(request(&p, false)).await.unwrap();
    assert_eq!(r.outcome, "completed", "{r:?}");
    let pinned: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT workflow_version_id FROM shot_stage_configs WHERE shot_id = ?",
    )
    .bind(&r.created_shot_ids[1])
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(pinned, vec!["ref-version".to_string()]);
    f.pool.close().await;
}
#[tokio::test]
async fn unknown_pins_keep_failing_without_a_version_warning() {
    let f = preview_fixture().await;
    let path = f.root.join("manifest.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    value["generators"]["reference"]["workflowVersionId"] = SUPERSEDED_VEDA_VERSION.into();
    std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(p.error_count, 1, "{:?}", p.rows);
    assert!(
        !p.warnings.iter().any(|w| w.contains("版本已更新")),
        "{:?}",
        p.warnings
    );
    f.pool.close().await;
}
#[tokio::test]
async fn rescan_has_versioned_suffix_and_discard_or_expiry_cannot_reopen() {
    let fixture = preview_fixture().await;
    let first = fixture
        .service
        .pick(
            "prj_00000000-0000-4000-8000-000000000001",
            fixture.root.clone(),
        )
        .await
        .unwrap();
    let next = fixture
        .service
        .rescan(
            &first.session_id,
            PreviewOptions {
                generator_rebindings: BTreeMap::new(),
                name_suffix: Some(" copy".into()),
                legacy: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(next.preview_version, first.preview_version + 1);
    assert!(next.rows[0].name.ends_with(" copy"));
    fixture.service.discard(&first.session_id).await.unwrap();
    assert!(fixture
        .service
        .rescan(&first.session_id, PreviewOptions::default())
        .await
        .is_err());
    let view = fixture
        .service
        .pick(
            "prj_00000000-0000-4000-8000-000000000001",
            fixture.root.clone(),
        )
        .await
        .unwrap();
    fixture
        .service
        .sessions
        .lock()
        .await
        .get_mut(&view.session_id)
        .unwrap()
        .created_at -= chrono::Duration::minutes(31);
    assert!(fixture
        .service
        .rescan(&view.session_id, PreviewOptions::default())
        .await
        .is_err());
    assert!(fixture
        .service
        .pick(
            "prj_00000000-0000-4000-8000-000000000002",
            fixture.root.clone()
        )
        .await
        .is_err());
    fixture.pool.close().await;
}
#[tokio::test]
async fn formal_constraints_and_missing_or_bad_images_are_row_errors() {
    let fixture = preview_fixture().await;
    std::fs::write(fixture.root.join("images/a.png"), b"not image").unwrap();
    let view = fixture
        .service
        .pick(
            "prj_00000000-0000-4000-8000-000000000001",
            fixture.root.clone(),
        )
        .await
        .unwrap();
    assert_eq!(view.valid_count, 1);
    let mut m: Manifest =
        serde_json::from_slice(&std::fs::read(fixture.root.join("manifest.json")).unwrap())
            .unwrap();
    m.shots[1].duration_seconds = Some(1);
    std::fs::write(
        fixture.root.join("manifest.json"),
        serde_json::to_vec(&m).unwrap(),
    )
    .unwrap();
    let view = fixture
        .service
        .rescan(&view.session_id, PreviewOptions::default())
        .await
        .unwrap();
    assert_eq!(view.valid_count, 0);
    assert!(view.rows[1]
        .errors
        .iter()
        .any(|e| e.code == "DURATION_OUT_OF_RANGE"));
    fixture.pool.close().await;
}
struct NoExecution;
#[async_trait::async_trait]
impl crate::application::ports::ComfyAdapter for NoExecution {
    async fn health_check(
        &self,
    ) -> Result<crate::application::ports::ComfyHealth, crate::application::ports::ComfyAdapterError>
    {
        panic!("import must not contact ComfyUI")
    }
    async fn get_system_stats(
        &self,
    ) -> Result<crate::application::ports::SystemStats, crate::application::ports::ComfyAdapterError>
    {
        panic!("import must not contact ComfyUI")
    }
    async fn get_object_info(
        &self,
    ) -> Result<serde_json::Value, crate::application::ports::ComfyAdapterError> {
        panic!("import must not contact ComfyUI")
    }
    async fn get_history(
        &self,
        _: &str,
    ) -> Result<crate::application::ports::ComfyHistory, crate::application::ports::ComfyAdapterError>
    {
        panic!("import must not contact ComfyUI")
    }
    async fn download_output(
        &self,
        _: &crate::application::ports::ComfyOutputFile,
    ) -> Result<
        crate::application::ports::ComfyOutputData,
        crate::application::ports::ComfyAdapterError,
    > {
        panic!("import must not download")
    }
    async fn submit_workflow(
        &self,
        _: &str,
        _: &str,
        _: serde_json::Value,
    ) -> Result<
        crate::application::ports::PromptSubmission,
        crate::application::ports::ComfyAdapterError,
    > {
        panic!("import must not submit GPU")
    }
    async fn subscribe_events(
        &self,
        _: &str,
    ) -> Result<
        Box<dyn crate::application::ports::ComfyEventSubscription>,
        crate::application::ports::ComfyAdapterError,
    > {
        panic!("import must not subscribe")
    }
}
#[derive(Default)]
struct CountStart(std::sync::atomic::AtomicUsize);
#[async_trait::async_trait]
impl ImportStart for CountStart {
    async fn start(&self, _: &str, _: &str) -> Result<ProductionStartDisposition, ImportFailure> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(ProductionStartDisposition::Started)
    }
}
fn commit_services(
    pool: &sqlx::SqlitePool,
    definitions: Arc<dyn GenerationDefinitionRepository>,
    entities: Arc<StoryEntityService>,
    start: Arc<CountStart>,
) -> CommitServices {
    use crate::application::*;
    use crate::infrastructure::database::repositories::{
        story_entity::SqliteShotRowEditRepository, story_entity::SqliteStoryEntityRepository,
        SqliteShotVideoInputRepository,
    };
    use crate::infrastructure::database::*;
    let clock = Arc::new(PreviewClock);
    let shots = Arc::new(SqliteShotRepository::new(pool.clone()));
    let assets = Arc::new(SqliteAssetRepository::new(pool.clone()));
    let projects = Arc::new(SqliteProjectRepository::new(pool.clone()));
    let tasks = Arc::new(SqliteTaskRepository::new(pool.clone()));
    let snapshots = Arc::new(SqliteGenerationSnapshotRepository::new(pool.clone()));
    let queue_repo = Arc::new(SqliteProductionQueueRepository::new(pool.clone()));
    let prompts = Arc::new(SqlitePromptLibraryRepository::new(pool.clone()));
    let store = Arc::new(crate::infrastructure::filesystem::FileSystemAssetStore::new());
    let comfy = Arc::new(NoExecution);
    let admission = Arc::new(PreviewAdmission);
    let preparer = Arc::new(generation_input_preparer::GenerationInputPreparer::new(
        assets.clone(),
        store.clone(),
        projects.clone(),
        comfy.clone(),
    ));
    let inputs = Arc::new(
        shot_video_input_service::ShotVideoInputService::new(
            assets.clone(),
            Arc::new(SqliteShotVideoInputRepository::new(pool.clone())),
            shots.clone(),
            definitions.clone(),
            admission.clone(),
            preparer,
            clock.clone(),
        )
        .with_story_entities(Arc::new(SqliteStoryEntityRepository::new(pool.clone()))),
    );
    let generation = Arc::new(generation_service::GenerationService::new(
        tasks.clone(),
        snapshots.clone(),
        definitions.clone(),
        comfy.clone(),
        projects.clone(),
        store.clone(),
        assets.clone(),
        clock.clone(),
    ));
    let recovery = Arc::new(task_recovery_service::TaskRecoveryService::new(
        tasks.clone(),
        snapshots,
        assets.clone(),
        comfy,
        projects.clone(),
        store.clone(),
        clock.clone(),
        Arc::new(ports::NoopTaskUpdateSink),
    ));
    let queue = Arc::new(
        production_queue_service::ProductionQueueService::new(
            queue_repo.clone(),
            tasks.clone(),
            definitions.clone(),
            generation,
            queue_repo.clone(),
            recovery,
            clock.clone(),
        )
        .with_new_generation_admission(admission.clone()),
    );
    let query = Arc::new(task_query_service::TaskQueryService::new(
        tasks.clone(),
        assets.clone(),
        definitions.clone(),
    ));
    let shot = Arc::new(
        shot_service::ShotService::new(
            shots.clone(),
            tasks.clone(),
            assets.clone(),
            definitions.clone(),
            prompts.clone(),
            query,
            queue_repo.clone(),
            clock.clone(),
        )
        .with_asset_query(Arc::new(
            crate::application::asset_query_service::AssetQueryService::new(
                Arc::new(crate::infrastructure::database::SqliteAssetRepository::new(
                    pool.clone(),
                )),
                Arc::new(crate::infrastructure::filesystem::FileSystemAssetStore::new()),
                Arc::new(
                    crate::infrastructure::database::SqliteProjectRepository::new(pool.clone()),
                ),
            ),
        ))
        .with_row_edit_repository(Arc::new(SqliteShotRowEditRepository::new(pool.clone())))
        .with_stage_prompt_repository(shots.clone())
        .with_video_inputs(inputs.clone()),
    );
    let batch = Arc::new(
        shot_batch_service::ShotBatchService::new(
            shots.clone(),
            queue_repo,
            tasks,
            assets.clone(),
            definitions.clone(),
            projects.clone(),
            clock.clone(),
        )
        .with_stage_prompt_repository(shots.clone())
        .with_video_inputs(inputs.clone())
        .with_new_generation_admission(admission),
    );
    let _ = entities;
    CommitServices {
        bulk: Arc::new(shot_bulk_service::ShotBulkService::new(
            shots,
            definitions,
            prompts,
            clock.clone(),
        )),
        shots: shot,
        source: Arc::new(source_asset_import_service::SourceAssetImportService::new(
            projects.clone(),
            store.clone(),
            assets.clone(),
            clock,
        )),
        inputs,
        batch,
        queue,
        deletion: Arc::new(asset_deletion_service::AssetDeletionService::new(
            assets,
            Arc::new(SqliteAssetDeletionRepository::new(pool.clone())),
            projects,
            store,
        )),
        start,
    }
}
fn request(preview: &Preview, queue: bool) -> CommitRequest {
    CommitRequest {
        session_id: preview.session_id.clone(),
        preview_version: preview.preview_version,
        manifest_sha256: preview.manifest_sha256.clone(),
        include_row_keys: preview
            .rows
            .iter()
            .filter(|r| r.errors.is_empty())
            .map(|r| r.row_key.clone())
            .collect(),
        create_queue: queue,
        auto_start: false,
        name_suffix: preview.name_suffix.clone(),
    }
}
async fn count(pool: &sqlx::SqlitePool, table: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
        .fetch_one(pool)
        .await
        .unwrap()
}
async fn assert_no_execution(pool: &sqlx::SqlitePool) {
    assert_eq!(count(pool, "tasks").await, 0);
    // Authoritative Prepare creates NULL-task links to pending items, not results.
    let invalid_links:i64=sqlx::query_scalar("SELECT COUNT(*) FROM shot_generation_links l LEFT JOIN production_batch_items i ON i.id=l.production_batch_item_id WHERE l.task_id IS NOT NULL OR i.id IS NULL OR i.status!='PENDING'").fetch_one(pool).await.unwrap();
    assert_eq!(invalid_links, 0);
    let generated: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM assets WHERE source_task_id IS NOT NULL OR category!='source_image'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(generated, 0);
    assert!(sqlx::query("PRAGMA foreign_key_check")
        .fetch_all(pool)
        .await
        .unwrap()
        .is_empty());
}
#[tokio::test]
async fn reference_only_in_summary_is_prechecked_bound_and_frozen() {
    let f = preview_fixture().await;
    let path = f.root.join("manifest.json");
    let mut m = parse_manifest(&std::fs::read(&path).unwrap()).unwrap();
    let shot = &mut m.shots[1];
    shot.prompt = "A person turns toward the door.".into();
    shot.references.clear();
    shot.summary = Some("@Missing turns toward the door.".into());
    std::fs::write(&path, serde_json::to_vec(&m).unwrap()).unwrap();
    let invalid = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert!(invalid.rows[1]
        .errors
        .iter()
        .any(|e| e.code == "ENTITY_REFERENCE_UNKNOWN"));
    assert_eq!(count(&f.pool, "shots").await, 0);

    m.shots[1].summary = Some("@Alice turns toward the door.".into());
    m.shots[1].style = Some("Keep @Alice in soft light.".into());
    std::fs::write(&path, serde_json::to_vec(&m).unwrap()).unwrap();
    let preview = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert!(preview.rows[1].errors.is_empty(), "{:?}", preview.rows[1]);
    assert_eq!(preview.rows[1].entity_names, ["Alice"]);
    assert_eq!(preview.rows[1].reference_count, 1);
    let result = f.service.commit(request(&preview, true)).await.unwrap();
    assert_eq!(result.outcome, "completed", "{result:?}");
    assert_eq!(result.item_count, 2);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM shot_video_input_assets WHERE shot_id=? AND input_key='reference_images'")
                .bind(&result.created_shot_ids[1]).fetch_one(&f.pool).await.unwrap();
    assert_eq!(count, 1);
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
#[tokio::test]
async fn a_second_folder_import_is_prepared_while_a_video_task_is_running() {
    let f = preview_fixture().await;
    let preview = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let first = f.service.commit(request(&preview, true)).await.unwrap();
    assert_eq!(first.outcome, "completed", "{first:?}");
    let now = chrono::Utc::now().to_rfc3339();
    let seeded = sqlx::query("INSERT INTO tasks(id,project_id,workflow_id,workflow_version_id,recipe_id,status,progress_mode,progress_current,progress_total,prompt_id,created_at,queued_at,started_at)
         SELECT 'tsk_00000000-0000-4000-8000-0000000000aa',?1,v.workflow_id,i.workflow_version_id,i.recipe_id,'RUNNING','indeterminate',NULL,NULL,'p1',?2,?2,?2
         FROM shot_generation_links l JOIN production_batch_items i ON i.id=l.production_batch_item_id
         JOIN workflow_versions v ON v.id=i.workflow_version_id WHERE l.shot_id=?3 AND l.stage='video' LIMIT 1")
         .bind(TEST_PROJECT).bind(&now).bind(&first.created_shot_ids[0]).execute(&f.pool).await.unwrap();
    assert_eq!(seeded.rows_affected(), 1);
    sqlx::query("UPDATE shot_generation_links SET task_id='tsk_00000000-0000-4000-8000-0000000000aa' WHERE shot_id=? AND stage='video'")
                .bind(&first.created_shot_ids[0]).execute(&f.pool).await.unwrap();
    let second = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let again = f
        .service
        .rescan(
            &second.session_id,
            PreviewOptions {
                generator_rebindings: BTreeMap::new(),
                name_suffix: Some(" 二".into()),
                legacy: None,
            },
        )
        .await
        .unwrap();
    let r = f.service.commit(request(&again, true)).await.unwrap();
    assert_eq!(r.outcome, "completed", "{r:?}");
    assert!(r.failure.is_none());
    assert_ne!(r.batch_id, first.batch_id);
    assert_eq!(r.created_shot_ids.len(), 2);
    assert!(!r.auto_started && !r.auto_queued);
    assert_eq!(count(&f.pool, "shots").await, 4);
    assert_eq!(count(&f.pool, "tasks").await, 1);
    let services = f.service.commit_services.as_ref().unwrap();
    let detail = services
        .queue
        .get(TEST_PROJECT, r.batch_id.as_deref().unwrap())
        .await
        .unwrap();
    assert_eq!(
        detail.batch.status,
        crate::domain::ProductionBatchStatus::Ready
    );
    assert_eq!(detail.items.len(), 2);
    assert!(detail.items.iter().all(|item| item.task_id.is_none()));
    let original = services
        .batch
        .plan_for_shots(
            TEST_PROJECT,
            crate::domain::ShotStage::Video,
            &first.created_shot_ids[..1],
        )
        .await
        .unwrap();
    assert!(
        !original.rows[0].eligible,
        "same-shot generation must stay guarded"
    );
    f.pool.close().await;
}
#[test]
fn batch_error_reason_is_chinese_without_ids() {
    use crate::application::shot_batch_service::ShotBatchServiceError as E;
    assert_eq!(
        batch_error_reason(&E::InvalidInput("REF2VA 参考图重复：ast_00000000-1".into())),
        "REF2VA 参考图重复"
    );
    assert!(
        batch_error_reason(&E::InvalidInput("generation definition missing".into()))
            .starts_with("正式输入校验未通过")
    );
    assert!(batch_error_reason(&E::InvalidInput(format!(
        "{}: wfv_x/rcp_y",
        crate::application::minimax_video_product_policy::REQUIRED
    )))
    .contains("生成器版本"));
    assert_eq!(
        batch_error_reason(&E::NotFound("prj_x".into())),
        "项目不存在或已被删除"
    );
}
#[tokio::test]
async fn commit_real_sources_independent_slots_entities_and_frozen_queue_without_execution() {
    let f = preview_fixture().await;
    let preview = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(preview.valid_count, 2);
    let req = request(&preview, true);
    let result = f.service.commit(req.clone()).await.unwrap();
    assert_eq!(result.outcome, "completed", "{result:?}");
    assert_eq!(result.created_shot_ids.len(), 2);
    assert_eq!(result.imported_asset_ids.len(), 4);
    assert_eq!(result.created_entity_ids.len(), 1);
    assert!(!result.auto_started);
    let services = f.service.commit_services.as_ref().unwrap();
    let batch = services
        .queue
        .get(TEST_PROJECT, result.batch_id.as_ref().unwrap())
        .await
        .unwrap();
    assert_eq!(
        batch.batch.status,
        crate::domain::ProductionBatchStatus::Ready
    );
    assert_eq!(batch.items.len(), 2);
    assert!(batch.items.iter().all(|i| i.status
        == crate::domain::ProductionBatchItemStatus::Pending
        && i.task_id.is_none()));
    let input_rows:Vec<(String,String)>=sqlx::query_as("SELECT input_key,asset_id FROM shot_video_input_assets WHERE shot_id=? ORDER BY input_key,ordinal").bind(&result.created_shot_ids[0]).fetch_all(&f.pool).await.unwrap();
    assert_eq!(input_rows.len(), 2);
    assert_eq!(input_rows[0].0, "first_frame");
    assert_eq!(input_rows[1].0, "last_frame");
    assert_ne!(input_rows[0].1, input_rows[1].1);
    let names:Vec<String>=sqlx::query_scalar("SELECT a.original_name FROM shot_video_input_assets i JOIN assets a ON a.id=i.asset_id WHERE i.shot_id=? ORDER BY i.input_key,i.ordinal").bind(&result.created_shot_ids[0]).fetch_all(&f.pool).await.unwrap();
    assert_eq!(names, vec!["a.png", "b.png"]);
    let names:Vec<String>=sqlx::query_scalar("SELECT a.original_name FROM shot_video_input_assets i JOIN assets a ON a.id=i.asset_id WHERE i.shot_id=? ORDER BY i.ordinal").bind(&result.created_shot_ids[1]).fetch_all(&f.pool).await.unwrap();
    assert_eq!(names, vec!["c.png", "alice.png"]);
    let refs:i64=sqlx::query_scalar("SELECT COUNT(*) FROM shot_video_input_assets WHERE shot_id=? AND input_key='reference_images'").bind(&result.created_shot_ids[1]).fetch_one(&f.pool).await.unwrap();
    assert_eq!(refs, 2);
    let before: Vec<String> =
        sqlx::query_scalar("SELECT values_json FROM production_batch_items ORDER BY ordinal")
            .fetch_all(&f.pool)
            .await
            .unwrap();
    let prompts = vec![crate::application::ports::ShotStagePromptRecord {
        shot_id: result.created_shot_ids[0].clone(),
        stage: crate::domain::ShotStage::Video,
        prompt_text: "later edit".into(),
        prompt_entry_id: None,
        prompt_version_id: None,
        updated_at: chrono::Utc::now(),
    }];
    f.service
        .shots
        .update_stage_prompts_atomic(TEST_PROJECT, &prompts)
        .await
        .unwrap();
    let after: Vec<String> =
        sqlx::query_scalar("SELECT values_json FROM production_batch_items ORDER BY ordinal")
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert_eq!(before, after);
    let again = f.service.commit(req).await.unwrap();
    assert_eq!(again.created_shot_ids, result.created_shot_ids);
    assert!(again.warnings.iter().any(|w| w.contains("没有重复写入")));
    assert_eq!(count(&f.pool, "shots").await, 2);
    assert_eq!(count(&f.pool, "assets").await, 4);
    assert_no_execution(&f.pool).await;
    let duplicate = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(duplicate.valid_count, 0);
    let suffixed = f
        .service
        .rescan(
            &duplicate.session_id,
            PreviewOptions {
                generator_rebindings: BTreeMap::new(),
                name_suffix: Some(" copy".into()),
                legacy: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(suffixed.valid_count, 2);
    f.pool.close().await;
}
/// Regression (project '111'): reused entities listed both as reference
/// paths and @ mentions were counted and bound twice (managed:{asset} plus
/// the manifest path), pushing shots past the 8-image limit.
async fn reimport_with_existing_entity_paths_and_mentions(
    same_bytes: bool,
) -> (PreviewFixture, Preview, ImportResult, String) {
    let f = preview_fixture().await;
    let first = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let done = f.service.commit(request(&first, true)).await.unwrap();
    assert_eq!(done.outcome, "completed", "{done:?}");
    let (old_cover, _) = alice(&f).await;
    let mut m: Manifest =
        serde_json::from_slice(&std::fs::read(f.root.join("manifest.json")).unwrap()).unwrap();
    let png = std::fs::read(f.root.join("images/alice.png")).unwrap();
    let mut refs = vec!["images/c.png".to_string()];
    for i in 0..if same_bytes { 6 } else { 5 } {
        let mut other = Vec::new();
        image::DynamicImage::new_rgb8(32 + i, 32)
            .write_to(
                &mut std::io::Cursor::new(&mut other),
                image::ImageFormat::Png,
            )
            .unwrap();
        let name = format!("images/d{i}.png");
        std::fs::write(f.root.join(&name), other).unwrap();
        refs.push(name);
    }
    if same_bytes {
        refs.insert(1, "images/alice.png".into());
    } else {
        refs.push("images/alice.png".into());
    }
    m.shots[1].references = refs;
    m.characters[0].description = Some("Tall woman in a red wool coat".into());
    std::fs::write(
        f.root.join("manifest.json"),
        serde_json::to_vec(&m).unwrap(),
    )
    .unwrap();
    if !same_bytes {
        let mut other = Vec::new();
        image::DynamicImage::new_rgb8(40, 40)
            .write_to(
                &mut std::io::Cursor::new(&mut other),
                image::ImageFormat::Png,
            )
            .unwrap();
        assert_ne!(other, png);
        std::fs::write(f.root.join("images/alice.png"), other).unwrap();
    }
    let again = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let preview = f
        .service
        .rescan(
            &again.session_id,
            PreviewOptions {
                generator_rebindings: BTreeMap::new(),
                name_suffix: Some(" copy".into()),
                legacy: None,
            },
        )
        .await
        .unwrap();
    let row = &preview.rows[1];
    assert!(row.errors.is_empty(), "{:?}", row.errors);
    // c + d0..d5 + Alice once = 8, within the limit (was 9 before).
    assert_eq!(row.reference_count, 8);
    assert_eq!(preview.valid_count, 2);
    let result = f.service.commit(request(&preview, true)).await.unwrap();
    assert_eq!(result.outcome, "completed", "{result:?}");
    (f, preview, result, old_cover)
}
async fn bound_reference_assets(f: &PreviewFixture, shot: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT asset_id FROM shot_video_input_assets WHERE shot_id=? AND input_key='reference_images' ORDER BY ordinal").bind(shot).fetch_all(&f.pool).await.unwrap()
}
async fn alice(f: &PreviewFixture) -> (String, String) {
    sqlx::query_as("SELECT cover_asset_id, description FROM story_entities WHERE name='Alice'")
        .fetch_one(&f.pool)
        .await
        .unwrap()
}
#[tokio::test]
async fn reused_entity_same_bytes_counts_and_binds_one_project_image() {
    let (f, preview, result, old_cover) =
        reimport_with_existing_entity_paths_and_mentions(true).await;
    let refs = bound_reference_assets(&f, &result.created_shot_ids[1]).await;
    assert_eq!(refs.len(), 8);
    assert_eq!(refs.iter().collect::<BTreeSet<_>>().len(), 8);
    let (cover, description) = alice(&f).await;
    assert_eq!(cover, old_cover);
    assert_eq!(refs.iter().filter(|r| **r == cover).count(), 1);
    assert_eq!(
        refs.get(1),
        Some(&cover),
        "R05: same-byte explicit cover remains Picture 2, not moved to the end"
    );
    assert_eq!(
        description, "",
        "R44: importing cannot replace an existing description"
    );
    assert!(!preview.rows[1]
        .warnings
        .iter()
        .any(|w| w.message.contains("导入包中的新图片")));
    assert_eq!(count(&f.pool, "story_entities").await, 1);
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
#[tokio::test]
async fn reused_entity_different_bytes_preserves_old_cover_and_explicit_picture() {
    let (f, preview, result, old_cover) =
        reimport_with_existing_entity_paths_and_mentions(false).await;
    assert!(preview
        .warnings
        .iter()
        .any(|warning| warning.contains("保留既有封面")));
    let refs = bound_reference_assets(&f, &result.created_shot_ids[1]).await;
    assert_eq!(refs.len(), 8);
    assert_eq!(refs.iter().collect::<BTreeSet<_>>().len(), 8);
    let (cover, _) = alice(&f).await;
    assert_eq!(cover, old_cover);
    assert_eq!(refs.iter().filter(|r| **r == cover).count(), 1);
    assert!(refs.contains(&old_cover));
    assert_ne!(
        refs[refs.len() - 2],
        old_cover,
        "R05: the distinct explicit package picture is retained before the implicit cover"
    );
    let images: Vec<String> = sqlx::query_scalar("SELECT i.asset_id FROM story_entity_images i JOIN story_entities e ON e.id=i.entity_id WHERE e.name='Alice'")
                .fetch_all(&f.pool)
                .await
                .unwrap();
    assert_eq!(
        images,
        vec![old_cover],
        "R44: existing entity image membership is unchanged"
    );
    assert_eq!(count(&f.pool, "story_entities").await, 1);
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
#[tokio::test]
async fn r45_reused_entity_is_untouched_through_compensation() {
    let f = preview_fixture().await;
    let first = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(
        f.service
            .commit(request(&first, true))
            .await
            .unwrap()
            .outcome,
        "completed"
    );
    let before = alice(&f).await;
    let mut m: Manifest =
        serde_json::from_slice(&std::fs::read(f.root.join("manifest.json")).unwrap()).unwrap();
    m.shots[1].references.push("images/alice.png".into());
    m.characters[0].description = Some("Tall woman in a red wool coat".into());
    std::fs::write(
        f.root.join("manifest.json"),
        serde_json::to_vec(&m).unwrap(),
    )
    .unwrap();
    let mut other = Vec::new();
    image::DynamicImage::new_rgb8(40, 40)
        .write_to(
            &mut std::io::Cursor::new(&mut other),
            image::ImageFormat::Png,
        )
        .unwrap();
    std::fs::write(f.root.join("images/alice.png"), other).unwrap();
    let again = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let preview = f
        .service
        .rescan(
            &again.session_id,
            PreviewOptions {
                generator_rebindings: BTreeMap::new(),
                name_suffix: Some(" copy".into()),
                legacy: None,
            },
        )
        .await
        .unwrap();
    f.service.faults.lock().unwrap().insert("C1");
    let r = f.service.commit(request(&preview, true)).await.unwrap();
    assert_eq!(r.outcome, "compensated", "{r:?}");
    assert_eq!(alice(&f).await, before);
    f.pool.close().await;
}
#[test]
fn reused_entity_description_fills_only_empty_or_non_english() {
    let en = Some("Tall woman in a red coat");
    assert_eq!(fill_description("", en).as_deref(), en);
    assert_eq!(fill_description("红衣高个女子", en).as_deref(), en);
    assert_eq!(fill_description("A short man", en), None);
    assert_eq!(fill_description("", Some("红衣女子")), None);
    assert_eq!(fill_description("", None), None);
}
#[tokio::test]
async fn all_committed_substeps_compensate_and_terminal_repeat_never_writes() {
    for stage in ["A", "B", "C1", "C2", "C3", "C4", "D", "E", "E_AFTER"] {
        let f = preview_fixture().await;
        let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
        let req = request(&p, true);
        f.service.faults.lock().unwrap().insert(stage);
        let r = f.service.commit(req.clone()).await.unwrap();
        assert_eq!(r.outcome, "compensated", "stage={stage}: {r:?}");
        assert_eq!(r.failure.as_ref().unwrap().stage, stage);
        for table in ["shots", "story_entities", "assets", "production_batches"] {
            assert_eq!(count(&f.pool, table).await, 0, "{stage}/{table}: {r:?}");
        }
        let repeat = f.service.commit(req).await.unwrap();
        assert_eq!(repeat.outcome, r.outcome);
        assert_no_execution(&f.pool).await;
        f.pool.close().await;
    }
}
#[tokio::test]
async fn failed_cleanup_reports_partial_and_never_retries_writes() {
    let f = preview_fixture().await;
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let req = request(&p, false);
    f.service
        .faults
        .lock()
        .unwrap()
        .extend(["C3", "DELETE_ASSET"]);
    let r = f.service.commit(req.clone()).await.unwrap();
    assert_eq!(r.outcome, "partial");
    assert_eq!(r.failure.unwrap().stage, "C3");
    assert_eq!(r.residual.asset_ids.len(), 4);
    assert!(!r.compensation_errors.is_empty());
    f.service.faults.lock().unwrap().clear();
    let r2 = f.service.commit(req).await.unwrap();
    assert_eq!(r2.outcome, "partial");
    assert_eq!(count(&f.pool, "assets").await, 4);
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
#[tokio::test]
async fn r07_rebuilt_preview_cannot_substitute_new_image_bytes_for_confirmation() {
    struct MutatingAdmission {
        path: PathBuf,
        once: std::sync::atomic::AtomicBool,
    }
    #[async_trait::async_trait]
    impl NewGenerationAdmission for MutatingAdmission {
        async fn is_available_for_new_generation(
            &self,
            _: &str,
            _: &str,
        ) -> Result<bool, crate::application::ports::RepositoryError> {
            if !self.once.swap(true, std::sync::atomic::Ordering::SeqCst) {
                let mut bytes = Vec::new();
                image::DynamicImage::new_rgb8(48, 32)
                    .write_to(
                        &mut std::io::Cursor::new(&mut bytes),
                        image::ImageFormat::Png,
                    )
                    .unwrap();
                std::fs::write(&self.path, bytes).unwrap();
            }
            Ok(true)
        }
    }
    let mut f = preview_fixture().await;
    let preview = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    f.service.admission = Arc::new(MutatingAdmission {
        path: f.root.join("images/c.png"),
        once: std::sync::atomic::AtomicBool::new(false),
    });
    assert_eq!(
        f.service
            .commit(request(&preview, false))
            .await
            .unwrap_err()
            .code,
        "STALE_PREVIEW"
    );
    assert_eq!(count(&f.pool, "shots").await, 0);
    assert_eq!(count(&f.pool, "assets").await, 0);
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
#[tokio::test]
async fn r49_terminal_receipt_is_bound_to_original_selection_and_contains_stable_rows() {
    let f = preview_fixture().await;
    let preview = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let request = request(&preview, false);
    let result = f.service.commit(request.clone()).await.unwrap();
    assert_eq!(result.created_rows.len(), 2);
    for (receipt, row) in result.created_rows.iter().zip(&preview.rows) {
        assert_eq!(receipt.row_key, row.row_key);
        assert_eq!(receipt.name, row.name);
        assert!(result.created_shot_ids.contains(&receipt.shot_id));
    }
    let mut changed = request.clone();
    changed.include_row_keys.truncate(1);
    assert_eq!(
        f.service.commit(changed).await.unwrap_err().code,
        "SESSION_CONSUMED"
    );
    assert_eq!(
        f.service.commit(request).await.unwrap().created_shot_ids,
        result.created_shot_ids
    );
    assert_eq!(count(&f.pool, "shots").await, 2);
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
#[tokio::test]
async fn r47_missing_existing_cover_file_is_visible_during_preview() {
    let f = preview_fixture().await;
    let preview = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    f.service.commit(request(&preview, false)).await.unwrap();
    let (cover, _) = alice(&f).await;
    let path: String = sqlx::query_scalar("SELECT storage_path FROM assets WHERE id = ?")
        .bind(cover)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    std::fs::remove_file(path).unwrap();
    let preview = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert!(preview.rows[1]
        .errors
        .iter()
        .any(|issue| issue.code == "IMAGE_INVALID"));
    assert_eq!(count(&f.pool, "shots").await, 2);
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
#[tokio::test]
async fn stale_tokens_changed_bytes_and_duplicate_selection_reject_before_writes() {
    let f = preview_fixture().await;
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let mut req = request(&p, false);
    req.preview_version += 1;
    assert_eq!(
        f.service.commit(req).await.unwrap_err().code,
        "STALE_PREVIEW"
    );
    let mut req = request(&p, false);
    req.include_row_keys.push(req.include_row_keys[0].clone());
    assert!(f.service.commit(req).await.is_err());
    std::fs::write(f.root.join("images/a.png"), b"changed").unwrap();
    assert_eq!(
        f.service.commit(request(&p, false)).await.unwrap_err().code,
        "STALE_PREVIEW"
    );
    assert_eq!(count(&f.pool, "assets").await, 0);
    assert_eq!(count(&f.pool, "shots").await, 0);
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
#[test]
fn shot_sort_requires_unambiguous_numbering() {
    assert_eq!(shot_number("01 · 开场"), Some((0, 0, 1)));
    assert_eq!(shot_number("镜头 10"), Some((0, 0, 10)));
    assert_eq!(shot_number("Shot 2 close-up"), Some((0, 0, 2)));
    assert_eq!(shot_number("E01-023 交接"), Some((1, 1, 23)));
    assert_eq!(shot_number("S42-05"), Some((2, 42, 5)));
    assert_eq!(shot_number("1.5s timing"), None);
    assert_eq!(shot_number("V2 画面测试"), None);

    let mut rows = manifest().shots;
    rows[0].name = Some("10 · 镜头A".into());
    rows[1].name = Some("10 · 镜头B".into());
    assert!(!order_numbered_shots(&mut rows));
    assert_eq!(rows[0].name.as_deref(), Some("10 · 镜头A"));
}

#[test]
fn numbered_script_pairs_to_numbered_images_before_import_sort() {
    let entries = vec![
        (
            Some("10 · End".into()),
            "last".into(),
            AutoShotMeta::default(),
        ),
        (
            Some("01 · Open".into()),
            "first".into(),
            AutoShotMeta::default(),
        ),
        (
            Some("02 · Middle".into()),
            "second".into(),
            AutoShotMeta::default(),
        ),
    ];
    let mismatched = ["01.png".into(), "02.png".into(), "03.png".into()];
    assert!(pair_script(&mismatched, vec![None; 3], entries.clone(), &mut vec![]).is_err());
    let matched = ["01.png".into(), "02.png".into(), "10.png".into()];
    let paired = pair_script(&matched, vec![None; 3], entries, &mut vec![]).unwrap();
    let prompts: Vec<_> = paired.into_iter().map(|entry| entry.unwrap().1).collect();
    assert_eq!(prompts, ["first", "second", "last"]);
}

#[tokio::test]
async fn numbered_folder_shots_share_preview_storyboard_and_pending_queue_order() {
    assert_manifest_pipeline_order(None, ["01 · 开头", "02 · 发展", "10 · 结尾"]).await;
}

#[tokio::test]
async fn explicit_h3_order_reaches_storyboard_and_queue_without_sorting() {
    assert_manifest_pipeline_order(
        Some(ManifestShotOrder::Manifest),
        ["10 · 结尾", "01 · 开头", "02 · 发展"],
    )
    .await;
}

async fn assert_manifest_pipeline_order(policy: Option<ManifestShotOrder>, expected: [&str; 3]) {
    let f = preview_fixture().await;
    let file = f.root.join("manifest.json");
    let mut m = parse_manifest(&std::fs::read(&file).unwrap()).unwrap();
    m.shots.truncate(2);
    m.shots.push(m.shots[0].clone());
    m.shot_order = policy;
    for (shot, name) in m
        .shots
        .iter_mut()
        .zip(["10 · 结尾", "01 · 开头", "02 · 发展"])
    {
        shot.name = Some(name.to_owned());
        shot.id = None;
    }
    std::fs::write(&file, serde_json::to_vec(&m).unwrap()).unwrap();

    let root = f.root.clone();
    assert_folder_import_pipeline_order(f, root, &expected).await;
}

#[tokio::test]
#[ignore = "requires Python 3 to run the H3 authoring pipeline"]
async fn generated_h3_continuity_package_imports_and_exports_in_authored_order() {
    let f = preview_fixture().await;
    let m = parse_manifest(&std::fs::read(f.root.join("manifest.json")).unwrap()).unwrap();
    let pair = &m.generators[&Mode::Image];
    let generator = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../H3-Context-IR/tests/acceptance.py");
    let published = f._temp.path().join("h3-published");
    let result = std::process::Command::new("python")
        .args(["-X", "utf8", "-B", "-c"])
        .arg(r#"
import pathlib, runpy, sys
suite = runpy.run_path(sys.argv[1])
out = pathlib.Path(sys.argv[2])
media_root = out.with_name('h3-synthetic-media')
doc = suite['make_document'](suite['make_assets'](media_root))
first, second = [clip for clip in doc['clips'] if clip['id'] in ('frame-01', 'frame-02')]
doc['clips'] = [first, second]
doc['user_intent']['locked_dialogue'] = []
first.update(id='S1-02', name='S1-02 Opening', resolution_preset='0.98')
second.update(id='S1-01', name='S1-01 Continuation', resolution_preset='0.98')
second['shots'][0]['before_state'] = first['shots'][-1]['after_state']
second['events'][0]['before_state'] = first['shots'][-1]['after_state']
second['continuity'].update(from_previous='S1-02', render_handoffs=True)
director = suite['director']
compiled = director.compile_document(doc, media_root)
director.publish(*compiled, {'image': {'workflowVersionId': sys.argv[3], 'recipeId': sys.argv[4]}}, out)
"#)
        .arg(generator)
        .arg(&published)
        .arg(&pair.workflow_version_id)
        .arg(&pair.recipe_id)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_folder_import_pipeline_order(
        f,
        published.join("production_package"),
        &["S1-02 Opening", "S1-01 Continuation"],
    )
    .await;
}

async fn assert_folder_import_pipeline_order(
    f: PreviewFixture,
    root: std::path::PathBuf,
    expected: &[&str],
) {
    let preview = f.service.pick(TEST_PROJECT, root).await.unwrap();
    let preview_names: Vec<_> = preview.rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(preview_names, expected);
    let mut request = request(&preview, true);
    request.include_row_keys.reverse();
    let receipt = f.service.commit(request).await.unwrap();
    assert_eq!(receipt.outcome, "completed", "{receipt:?}");
    let saved: Vec<String> = sqlx::query_scalar("SELECT name FROM shots ORDER BY ordinal, id")
        .fetch_all(&f.pool)
        .await
        .unwrap();
    assert_eq!(saved, expected);
    let queued: Vec<String> = sqlx::query_scalar(
        "SELECT s.name FROM production_batch_items i
                 JOIN shot_generation_links l ON l.production_batch_item_id = i.id
                 JOIN shots s ON s.id = l.shot_id
                 WHERE i.batch_id = ? ORDER BY i.ordinal, i.id",
    )
    .bind(receipt.batch_id.as_deref().unwrap())
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(queued, expected);

    // Drive the real export's ordering using the persisted ordinals in reverse input order.
    use crate::application::product::selected_export::{copy_selected_videos, ExportSource};
    let clip = f._temp.path().join("synthetic.mp4");
    std::fs::write(&clip, b"order test").unwrap();
    let sources: Vec<(i64, String, String)> =
        sqlx::query_as("SELECT ordinal, id, name FROM shots ORDER BY ordinal DESC")
            .fetch_all(&f.pool)
            .await
            .unwrap();
    let sources: Vec<_> = sources
        .into_iter()
        .map(|(ordinal, shot_id, shot_name)| ExportSource {
            ordinal,
            asset_id: format!("asset-{ordinal}"),
            shot_id,
            shot_name,
            path: Some((clip.clone(), sha(b"order test"), 10)),
            error: None,
        })
        .collect();
    let export = copy_selected_videos(f._temp.path(), &sources).unwrap();
    assert_eq!(export.exported, expected.len());
    assert_eq!(
        export
            .entries
            .iter()
            .map(|entry| entry.shot_name.as_str())
            .collect::<Vec<_>>(),
        expected
    );
    assert_no_execution(&f.pool).await;
}

#[tokio::test]
async fn selection_imports_only_used_files_and_explicit_start_uses_existing_admission_seam() {
    let f = preview_fixture().await;
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let mut req = request(&p, true);
    req.include_row_keys.truncate(1);
    req.auto_start = true;
    let r = f.service.commit(req).await.unwrap();
    assert_eq!(r.outcome, "completed", "{r:?}");
    assert!(r.auto_started);
    assert_eq!(r.imported_asset_ids.len(), 2);
    assert!(r.created_entity_ids.is_empty());
    assert_eq!(r.item_count, 1);
    assert_eq!(f.start.0.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
#[tokio::test]
async fn project_raii_lock_writing_state_and_panic_cannot_repeat_import() {
    let f = preview_fixture().await;
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let guard = ProjectImportGuard::acquire(f.service.project_locks.clone(), TEST_PROJECT).unwrap();
    assert_eq!(
        f.service.commit(request(&p, false)).await.unwrap_err().code,
        "IMPORT_IN_PROGRESS"
    );
    drop(guard);
    let service = Arc::new(f.service);
    service.faults.lock().unwrap().insert("B_PANIC");
    let req = request(&p, false);
    let other = req.clone();
    let task = {
        let service = service.clone();
        tokio::spawn(async move { service.commit(req).await })
    };
    assert!(task.await.unwrap_err().is_panic());
    assert!(service.project_locks.lock().unwrap().is_empty());
    assert_eq!(
        service.commit(other).await.unwrap_err().code,
        "SESSION_CONSUMED"
    );
    assert!(service
        .rescan(&p.session_id, PreviewOptions::default())
        .await
        .is_err());
    assert!(service.discard(&p.session_id).await.is_err());
    assert_eq!(count(&f.pool, "assets").await, 4);
    assert_no_execution(&f.pool).await;
    let restarted = FolderBatchImportService::new(
        service.definitions.clone(),
        service.admission.clone(),
        service.shots.clone(),
        service.entities.clone(),
        service.assets.clone(),
        service.projects.clone(),
        service.clock.clone(),
    )
    .with_journal(service.journal.as_ref().unwrap().clone());
    let preview = restarted.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(preview.unfinished_imports.len(), 1);
    let op = &preview.unfinished_imports[0];
    assert_eq!(op.id, p.session_id);
    assert_eq!(op.stage, "B");
    assert_eq!(
        op.assets.len(),
        4,
        "IDs were persisted before the first asset write"
    );
    assert!(op.shots.is_empty() && op.entities.is_empty() && op.batch.is_none());
    assert_eq!(f.start.0.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(restarted
        .acknowledge_interrupted("prj_00000000-0000-4000-8000-000000000002", &op.id)
        .await
        .is_err());
    restarted
        .acknowledge_interrupted(TEST_PROJECT, &op.id)
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM folder_import_owned_resources WHERE operation_id=?"
        )
        .bind(&op.id)
        .fetch_one(&f.pool)
        .await
        .unwrap(),
        0
    );
    assert!(restarted
        .acknowledge_interrupted(TEST_PROJECT, &op.id)
        .await
        .is_err());
    assert!(restarted
        .unfinished_imports(TEST_PROJECT, None, None)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        count(&f.pool, "assets").await,
        4,
        "review never deletes assets"
    );
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
#[tokio::test]
async fn overlapping_commits_and_stale_suffix_cannot_duplicate_imports() {
    let f = preview_fixture().await;
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let old = request(&p, false);
    let p = f
        .service
        .rescan(
            &p.session_id,
            PreviewOptions {
                generator_rebindings: BTreeMap::new(),
                name_suffix: Some(" v2".into()),
                legacy: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        f.service.commit(old).await.unwrap_err().code,
        "STALE_PREVIEW"
    );
    let req = request(&p, false);
    let (a, b) = tokio::join!(f.service.commit(req.clone()), f.service.commit(req));
    assert!(
        a.as_ref().is_ok_and(|r| r.outcome == "completed")
            || b.as_ref().is_ok_and(|r| r.outcome == "completed")
    );
    for r in [a, b] {
        if let Err(e) = r {
            assert_eq!(e.code, "IMPORT_IN_PROGRESS");
        }
    }
    assert_eq!(count(&f.pool, "shots").await, 2);
    assert_eq!(count(&f.pool, "assets").await, 4);
    assert_eq!(count(&f.pool, "story_entities").await, 1);
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
fn add_prop_entity(f: &PreviewFixture, kind: &str) {
    let path = f.root.join("manifest.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    value["characters"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "name": "调阅签", "kind": kind, "images": ["images/prop.png"]
        }));
    value["shots"][1]["prompt"] = "@Alice 拿起 @调阅签".into();
    std::fs::copy(f.root.join("images/a.png"), f.root.join("images/prop.png")).unwrap();
    std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
}
#[tokio::test]
async fn manifest_prop_entity_is_created_bound_and_invalid_kind_rejected() {
    let f = preview_fixture().await;
    add_prop_entity(&f, "prop");
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(p.valid_count, 2, "{:?}", p.rows);
    let prop = p.characters.iter().find(|e| e.name == "调阅签").unwrap();
    assert_eq!(
        (prop.kind.as_str(), prop.action.as_str()),
        ("prop", "create")
    );
    assert_eq!(p.rows[1].entity_names, vec!["Alice", "调阅签"]);
    let r = f.service.commit(request(&p, false)).await.unwrap();
    assert_eq!(r.outcome, "completed", "{r:?}");
    assert_eq!(r.created_entity_ids.len(), 2);
    let props = f
        .service
        .entities
        .list(
            TEST_PROJECT,
            Some(crate::domain::story_entity::StoryEntityKind::Prop),
        )
        .await
        .unwrap();
    assert_eq!(props.len(), 1);
    assert_eq!(props[0].name, "调阅签");
    assert_eq!(props[0].image_asset_ids.len(), 1);
    let names:Vec<String>=sqlx::query_scalar("SELECT a.original_name FROM shot_video_input_assets i JOIN assets a ON a.id=i.asset_id WHERE i.shot_id=? AND i.input_key='reference_images' ORDER BY i.ordinal").bind(&r.created_shot_ids[1]).fetch_all(&f.pool).await.unwrap();
    assert!(names.contains(&"prop.png".to_string()), "{names:?}");
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
    let f = preview_fixture().await;
    add_prop_entity(&f, "item");
    let err = f
        .service
        .pick(TEST_PROJECT, f.root.clone())
        .await
        .unwrap_err();
    assert_eq!(err.code, "INVALID_MANIFEST");
    assert_eq!(count(&f.pool, "story_entities").await, 0);
    f.pool.close().await;
}
#[tokio::test]
async fn manifest_composition_entity_is_created_and_bound_in_reference_mode() {
    let f = preview_fixture().await;
    let path = f.root.join("manifest.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    value["characters"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "name": "剧情01", "kind": "composition", "images": ["images/layout01.png"]
        }));
    value["shots"][1]["prompt"] = "@Alice 按 @剧情01 构图走向镜头".into();
    std::fs::copy(
        f.root.join("images/a.png"),
        f.root.join("images/layout01.png"),
    )
    .unwrap();
    std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(p.valid_count, 2, "{:?}", p.rows);
    let c = p.characters.iter().find(|e| e.name == "剧情01").unwrap();
    assert_eq!(
        (c.kind.as_str(), c.action.as_str()),
        ("composition", "create")
    );
    let r = f.service.commit(request(&p, false)).await.unwrap();
    assert_eq!(r.outcome, "completed", "{r:?}");
    let list = f
        .service
        .entities
        .list(
            TEST_PROJECT,
            Some(crate::domain::story_entity::StoryEntityKind::Composition),
        )
        .await
        .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "剧情01");
    let names:Vec<String>=sqlx::query_scalar("SELECT a.original_name FROM shot_video_input_assets i JOIN assets a ON a.id=i.asset_id WHERE i.shot_id=? AND i.input_key='reference_images' ORDER BY i.ordinal").bind(&r.created_shot_ids[1]).fetch_all(&f.pool).await.unwrap();
    assert!(names.contains(&"layout01.png".to_string()), "{names:?}");
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
#[tokio::test]
async fn detailed_composition_picture_hints_in_preview_and_readiness_without_blocking() {
    let f = preview_fixture().await;
    let path = f.root.join("manifest.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    value["characters"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "name": "剧情01", "kind": "composition", "images": ["images/layout01.png"]
        }));
    value["shots"][1]["prompt"] = "@Alice 按 @剧情01 构图走向镜头".into();
    std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    std::fs::write(
        f.root.join("images/layout01.png"),
        crate::application::shot_video_input_service::tests::noisy_png(),
    )
    .unwrap();
    let hint = "构图图「剧情01」细节较多，可能干扰场景，建议改用纯色背景、线稿或剪影";
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(p.valid_count, 2, "{:?}", p.rows);
    assert!(p.warnings.iter().any(|w| w == hint), "{:?}", p.warnings);
    let r = f.service.commit(request(&p, false)).await.unwrap();
    assert_eq!(r.outcome, "completed", "{r:?}");
    let rows: Vec<(String, i64, String)> = sqlx::query_as("SELECT i.asset_id, i.ordinal, a.sha256 FROM shot_video_input_assets i JOIN assets a ON a.id=i.asset_id WHERE i.shot_id=? AND i.input_key='reference_images' ORDER BY i.ordinal").bind(&r.created_shot_ids[1]).fetch_all(&f.pool).await.unwrap();
    let set = crate::domain::shot_context::ResolvedVideoInputSet {
        workflow_version_id: "ref-version".into(),
        recipe_id: "recipe".into(),
        instance_id: None,
        revision: None,
        inputs: rows
            .into_iter()
            .map(|(asset_id, ordinal, sha256)| {
                crate::domain::shot_context::ResolvedVideoInputAsset {
                    input_key: "reference_images".into(),
                    ordinal,
                    asset_id,
                    media_type: "image".into(),
                    sha256,
                    duration_ms: None,
                }
            })
            .collect(),
    };
    let services = f.service.commit_services.as_ref().unwrap();
    assert_eq!(
        services
            .inputs
            .composition_detail_hints(TEST_PROJECT, &set)
            .await,
        vec![hint.to_string()]
    );
    // Cached by content hash; still the same non-blocking hint.
    assert_eq!(
        services
            .inputs
            .composition_detail_hints(TEST_PROJECT, &set)
            .await,
        vec![hint.to_string()]
    );
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
fn add_composition_usage(f: &PreviewFixture, opening: &str, ending: &str, prompt: &str) {
    let path = f.root.join("manifest.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    for name in ["开场", "结尾"] {
        value["characters"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "name": name, "kind": "composition", "images": [format!("images/{name}.png")]
            }));
        std::fs::copy(
            f.root.join("images/a.png"),
            f.root.join(format!("images/{name}.png")),
        )
        .unwrap();
    }
    value["shots"][1]["prompt"] = prompt.into();
    value["shots"][1]["openingComposition"] = opening.into();
    value["shots"][1]["endingComposition"] = ending.into();
    std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
}
#[tokio::test]
async fn manifest_composition_usage_is_saved_and_invalid_names_rejected() {
    let f = preview_fixture().await;
    add_composition_usage(
        &f,
        "开场",
        "结尾",
        "按 @开场 的构图，@Alice 走近，最后停在 @结尾 的构图",
    );
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(p.valid_count, 2, "{:?}", p.rows);
    assert_eq!(p.rows[1].opening_composition.as_deref(), Some("开场"));
    assert_eq!(p.rows[1].ending_composition.as_deref(), Some("结尾"));
    let r = f.service.commit(request(&p, false)).await.unwrap();
    assert_eq!(r.outcome, "completed", "{r:?}");
    let usage: Vec<(String, String)> = sqlx::query_as("SELECT e.name, b.composition_usage FROM shot_story_entity_bindings b JOIN story_entities e ON e.id=b.entity_id WHERE b.shot_id=? AND b.composition_usage IS NOT NULL ORDER BY b.composition_usage DESC")
                .bind(&r.created_shot_ids[1]).fetch_all(&f.pool).await.unwrap();
    assert_eq!(
        usage,
        vec![
            ("开场".to_string(), "opening".to_string()),
            ("结尾".to_string(), "ending".to_string())
        ]
    );
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
    for (opening, ending, prompt, code) in [
        (
            "不存在",
            "结尾",
            "@开场 @Alice @结尾",
            "COMPOSITION_USAGE_UNKNOWN",
        ),
        (
            "Alice",
            "结尾",
            "@开场 @Alice @结尾",
            "COMPOSITION_USAGE_WRONG_KIND",
        ),
        (
            "开场",
            "开场",
            "@开场 @Alice @结尾",
            "COMPOSITION_USAGE_SAME",
        ),
        ("开场", "结尾", "@开场 @Alice", "COMPOSITION_USAGE_UNBOUND"),
    ] {
        let f = preview_fixture().await;
        add_composition_usage(&f, opening, ending, prompt);
        let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
        assert!(
            p.rows[1].errors.iter().any(|e| e.code == code),
            "{code}: {:?}",
            p.rows[1].errors
        );
        assert!(p.rows[1]
            .errors
            .iter()
            .all(|e| !e.message.contains("角色") || code == "COMPOSITION_USAGE_WRONG_KIND"));
        f.pool.close().await;
    }
}
#[tokio::test]
async fn existing_same_name_entity_with_other_kind_is_rejected_before_writes() {
    let f = preview_fixture().await;
    f.service
        .entities
        .create(
            TEST_PROJECT,
            crate::domain::story_entity::StoryEntityKind::Character,
            crate::domain::story_entity::StoryEntityUpsert {
                name: "调阅签".into(),
                description: String::new(),
                cover_asset_id: None,
                image_asset_ids: vec![],
            },
        )
        .await
        .unwrap();
    add_prop_entity(&f, "prop");
    let err = f
        .service
        .pick(TEST_PROJECT, f.root.clone())
        .await
        .unwrap_err();
    assert_eq!(err.code, "INVALID_MANIFEST");
    assert_eq!(count(&f.pool, "shots").await, 0);
    assert_eq!(count(&f.pool, "assets").await, 0);
    f.pool.close().await;
}
#[tokio::test]
async fn reused_entity_is_readonly_and_ignored_entity_images_are_never_imported() {
    let f = preview_fixture().await;
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let r = f.service.commit(request(&p, false)).await.unwrap();
    assert_eq!(r.outcome, "completed");
    let before = f.service.entities.list(TEST_PROJECT, None).await.unwrap();
    std::fs::remove_file(f.root.join("images/alice.png")).unwrap();
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let p = f
        .service
        .rescan(
            &p.session_id,
            PreviewOptions {
                generator_rebindings: BTreeMap::new(),
                name_suffix: Some(" second".into()),
                legacy: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(p.valid_count, 2);
    let r = f.service.commit(request(&p, false)).await.unwrap();
    assert_eq!(r.outcome, "completed", "{r:?}");
    assert!(r.created_entity_ids.is_empty());
    assert_eq!(r.reused_entity_ids.len(), 1);
    assert_eq!(r.imported_asset_ids.len(), 3);
    let after = f.service.entities.list(TEST_PROJECT, None).await.unwrap();
    assert_eq!(
        serde_json::to_value(before).unwrap(),
        serde_json::to_value(after).unwrap()
    );
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
#[tokio::test]
async fn formal_single_batch_limit_is_checked_before_any_writes() {
    let f = preview_fixture().await;
    let path = f.root.join("manifest.json");
    let mut m: Manifest = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let row = m.shots[0].clone();
    m.shots = (0..101)
        .map(|i| {
            let mut r = row.clone();
            r.id = Some(format!("id{i}"));
            r.name = Some(format!("shot{i}"));
            r
        })
        .collect();
    std::fs::write(&path, serde_json::to_vec(&m).unwrap()).unwrap();
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(p.valid_count, 101);
    assert_eq!(p.max_queue_items, 100);
    assert_eq!(
        f.service.commit(request(&p, true)).await.unwrap_err().code,
        "REFERENCE_LIMIT"
    );
    for table in ["shots", "assets", "story_entities", "production_batches"] {
        assert_eq!(count(&f.pool, table).await, 0);
    }
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
#[test]
fn source_storage_error_cannot_claim_verified_file_compensation() {
    let mut result = ImportResult::default();
    let e = source_failure(
        &mut result,
        super::super::source_asset_import_service::SourceAssetImportError::AssetPersistence {
            message: "private path".into(),
        },
    );
    assert!(result.residual.unverified_file_cleanup);
    assert_eq!(result.compensation_errors.len(), 1);
    assert_eq!(e.stage, "A");
    assert!(!e.message.contains("private"));
    let mut m = manifest();
    m.queue.name = Some("\n".into());
    assert!(parse_manifest(&serde_json::to_vec(&m).unwrap()).is_err());
}
fn legacy_options(pair: &Generator, width: i64, height: i64) -> PreviewOptions {
    let selection = crate::application::product::selection_ref::ExactGeneratorSelection {
        workflow_version_id: pair.workflow_version_id.clone(),
        recipe_id: pair.recipe_id.clone(),
    }
    .encode()
    .unwrap();
    PreviewOptions {
        generator_rebindings: BTreeMap::new(),
        name_suffix: None,
        legacy: Some(LegacyDefaults {
            selection_ref: selection,
            duration_seconds: 6,
            width,
            height,
        }),
    }
}
#[tokio::test]
async fn legacy_image_and_reference_require_explicit_exact_generator_and_recheck() {
    for (file, mode, data) in [
        (
            "h3-batch.json",
            Mode::Image,
            serde_json::json!([{"image":"images/a.png","prompt":"slow move"}]),
        ),
        (
            "h3-omni-batch.json",
            Mode::Reference,
            serde_json::json!([{"images":["images/c.png"],"videos":[],"audios":[],"prompt":"slow move"}]),
        ),
    ] {
        let f = preview_fixture().await;
        let path = f.root.join("manifest.json");
        let manifest: Manifest = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::write(f.root.join(file), serde_json::to_vec(&data).unwrap()).unwrap();
        let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
        assert_ne!(p.format_source, "manifest");
        assert_eq!(p.valid_count, 0);
        assert!(p.warnings.iter().any(|w| w.contains("旧版 H3")));
        assert_eq!(count(&f.pool, "assets").await, 0);
        let row = &p.rows[0];
        let options = legacy_options(&manifest.generators[&mode], row.width, row.height);
        let p = f.service.rescan(&p.session_id, options).await.unwrap();
        assert_eq!(p.valid_count, 1, "{:?}", p.rows);
        let r = f.service.commit(request(&p, false)).await.unwrap();
        assert_eq!(r.outcome, "completed", "{r:?}");
        assert_eq!(r.created_shot_ids.len(), 1);
        assert_eq!(r.imported_asset_ids.len(), 1);
        assert_no_execution(&f.pool).await;
        f.pool.close().await;
    }
}
#[tokio::test]
async fn legacy_media_ambiguity_and_modern_override_fail_closed() {
    let f = preview_fixture().await;
    let path = f.root.join("manifest.json");
    let original = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::write(
        f.root.join("h3-omni-batch.json"),
        br#"[{"images":["images/c.png"],"videos":["clip.mp4"],"audios":[],"prompt":"move"}]"#,
    )
    .unwrap();
    assert_eq!(
        f.service
            .pick(TEST_PROJECT, f.root.clone())
            .await
            .unwrap_err()
            .code,
        "UNSUPPORTED_LEGACY_MEDIA"
    );
    std::fs::write(
        f.root.join("h3-batch.json"),
        br#"[{"image":"images/a.png","prompt":"move"}]"#,
    )
    .unwrap();
    assert_eq!(
        f.service
            .pick(TEST_PROJECT, f.root.clone())
            .await
            .unwrap_err()
            .code,
        "INVALID_MANIFEST"
    );
    std::fs::write(&path, &original).unwrap();
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(p.format_source, "manifest");
    assert_eq!(p.valid_count, 2);
    let m: Manifest = serde_json::from_slice(&original).unwrap();
    let options = legacy_options(
        &m.generators[&Mode::Image],
        p.rows[0].width,
        p.rows[0].height,
    );
    assert_eq!(
        f.service
            .rescan(&p.session_id, options)
            .await
            .unwrap_err()
            .code,
        "INVALID_MANIFEST"
    );
    std::fs::write(&path, b"{}").unwrap();
    assert_eq!(
        f.service
            .pick(TEST_PROJECT, f.root.clone())
            .await
            .unwrap_err()
            .code,
        "INVALID_MANIFEST"
    );
    assert_eq!(count(&f.pool, "assets").await, 0);
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
struct RejectStart;
#[async_trait::async_trait]
impl ImportStart for RejectStart {
    async fn start(&self, _: &str, _: &str) -> Result<ProductionStartDisposition, ImportFailure> {
        Err(failure("QUEUE_START_FAILED", "正式启动未准入"))
    }
}
#[tokio::test]
async fn start_rejection_keeps_prepared_batch_and_never_compensates_or_executes() {
    let mut f = preview_fixture().await;
    f.service.commit_services.as_mut().unwrap().start = Arc::new(RejectStart);
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let mut req = request(&p, true);
    req.auto_start = true;
    let r = f.service.commit(req).await.unwrap();
    assert_eq!(r.outcome, "completed");
    assert!(!r.auto_started);
    assert!(r.warnings.iter().any(|w| w.contains("QUEUE_START_FAILED")));
    assert!(r.batch_id.is_some());
    assert_eq!(count(&f.pool, "shots").await, 2);
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
#[tokio::test]
async fn occ_conflict_retains_the_concurrent_input_and_never_deletes_its_shot() {
    let f = preview_fixture().await;
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    f.service.faults.lock().unwrap().insert("D_OCC");
    let req = request(&p, true);
    let r = f.service.commit(req.clone()).await.unwrap();
    assert_eq!(r.outcome, "partial");
    assert_eq!(r.failure.unwrap().stage, "D");
    assert_eq!(r.residual.shot_ids, vec![r.created_shot_ids[0].clone()]);
    assert!(r.batch_id.is_none());
    let kept: Vec<String> = sqlx::query_scalar(
        "SELECT input_key FROM shot_video_input_assets WHERE shot_id=? ORDER BY ordinal",
    )
    .bind(&r.created_shot_ids[0])
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(kept, vec!["first_frame"]);
    assert_eq!(count(&f.pool, "shots").await, 1);
    assert_no_execution(&f.pool).await;
    let again = f.service.commit(req).await.unwrap();
    assert_eq!(again.outcome, "partial");
    assert_eq!(again.created_shot_ids, r.created_shot_ids);
    assert_eq!(count(&f.pool, "shots").await, 1);
    f.pool.close().await;
}
#[tokio::test]
async fn r04_invalid_dimensions_do_not_compile_a_zero_by_zero_recipe() {
    let f = preview_fixture().await;
    let path = f.root.join("manifest.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    value["shots"][0]["width"] = 1280.into();
    value["shots"][0]["height"] = 720.into();
    std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let row = &p.rows[0];
    assert_eq!((row.width, row.height), (0, 0), "{row:?}");
    assert_eq!(
        row.errors
            .iter()
            .filter(|e| e.code == "RESOLUTION_UNSUPPORTED")
            .count(),
        1,
        "{:?}",
        row.errors
    );
    assert!(
        row.errors
            .iter()
            .all(|e| e.code == "RESOLUTION_UNSUPPORTED"),
        "{:?}",
        row.errors
    );
    f.pool.close().await;
}
fn reversed_composition_references(f: &PreviewFixture) {
    let path = f.root.join("manifest.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    value["shots"][1]["references"] = serde_json::json!([
        "images/c.png",
        "images/结尾.png",
        "images/alice.png",
        "images/开场.png"
    ]);
    std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
}
#[tokio::test]
async fn r11_handwritten_picture_tags_are_rejected_when_usage_reorders_references() {
    let f = preview_fixture().await;
    add_composition_usage(
        &f,
        "开场",
        "结尾",
        "按 <Picture 3> 和 @开场，@Alice 走近，最后停在 @结尾 的构图",
    );
    reversed_composition_references(&f);
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert!(
        p.rows[1]
            .errors
            .iter()
            .any(|e| e.code == "PICTURE_ORDER_AMBIGUOUS"),
        "{:?}",
        p.rows[1].errors
    );
    f.pool.close().await;
}
#[tokio::test]
async fn r70_preview_reference_order_matches_opening_and_ending_usage() {
    let f = preview_fixture().await;
    add_composition_usage(
        &f,
        "开场",
        "结尾",
        "按 @开场 的构图，@Alice 走近，最后停在 @结尾 的构图",
    );
    reversed_composition_references(&f);
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert!(p.rows[1].errors.is_empty(), "{:?}", p.rows[1].errors);
    let preview = &p.rows[1].reference_preview;
    assert_eq!(
        preview,
        &[
            "images/c.png",
            "images/开场.png",
            "images/alice.png",
            "images/结尾.png"
        ],
        "only composition slots move; the unrelated and character pictures retain their slots"
    );
    f.pool.close().await;
}
#[tokio::test]
async fn r48_only_true_input_conflicts_retain_shots_other_save_failures_compensate() {
    let f = preview_fixture().await;
    let p = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    f.service.faults.lock().unwrap().insert("D");
    let r = f.service.commit(request(&p, true)).await.unwrap();
    assert_eq!(r.outcome, "compensated", "{r:?}");
    assert_eq!(r.failure.as_ref().unwrap().stage, "D");
    assert!(!r.failure.as_ref().unwrap().message.is_empty());
    assert!(r.residual.shot_ids.is_empty(), "{r:?}");
    assert_eq!(count(&f.pool, "shots").await, 0);
    f.pool.close().await;
}
#[test]
fn numbered_text_keeps_frame_identity() {
    let images = ["01.png".to_owned(), "02.png".to_owned()];
    for script in [
        "2. second\n1. first",
        "镜头 2：second\n镜头 1：first",
        "## Shot 02\nsecond\n## Shot 01\nfirst",
    ] {
        let (_, entries) = split_smart_script(script, 2);
        let rows = pair_script(&images, vec![None; 2], entries, &mut Vec::new()).unwrap();
        assert_eq!(rows[0].as_ref().unwrap().1, "first");
        assert_eq!(rows[1].as_ref().unwrap().1, "second");
    }
}

#[tokio::test]
async fn mixed_explicit_media_requires_matching_implicit_shot_numbers() {
    let f = preview_fixture().await;
    let dir = f.root.parent().unwrap().join("mixed");
    std::fs::create_dir(&dir).unwrap();
    for name in ["01.png", "02.png", "03.png"] {
        std::fs::copy(f.root.join("images/a.png"), dir.join(name)).unwrap();
    }
    std::fs::write(dir.join("prompts.json"), r#"[{"name":"shot 01","prompt":"first","image":"01.png"},{"name":"shot 03","prompt":"third"},{"name":"shot 02","prompt":"second"}]"#).unwrap();
    let p = f.service.pick(TEST_PROJECT, dir).await.unwrap();
    assert_eq!(
        p.rows
            .iter()
            .find(|r| r.prompt == "third")
            .unwrap()
            .first_frame
            .as_deref(),
        Some("03.png")
    );
}
#[tokio::test]
async fn auto_folder_requires_unambiguous_relative_media_paths() {
    let f = preview_fixture().await;
    let dir = f.root.parent().unwrap().join("ambiguous");
    for sub in ["a", "b"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
        std::fs::copy(f.root.join("images/a.png"), dir.join(sub).join("hero.png")).unwrap();
    }
    std::fs::write(
        dir.join("prompts.json"),
        r#"[{"name":"scene","prompt":"hero","image":"hero.png"}]"#,
    )
    .unwrap();
    let error = f.service.pick(TEST_PROJECT, dir.clone()).await.unwrap_err();
    assert_eq!(error.code, "INVALID_MANIFEST");
    assert!(error.message.contains("a/hero.png") && error.message.contains("b/hero.png"));
    std::fs::write(
        dir.join("prompts.json"),
        r#"[{"name":"scene","prompt":"hero","image":"b/hero.png"}]"#,
    )
    .unwrap();
    let p = f.service.pick(TEST_PROJECT, dir).await.unwrap();
    assert_eq!(p.valid_count, 1);
    assert_eq!(p.rows[0].first_frame.as_deref(), Some("b/hero.png"));
}
#[tokio::test]
async fn audit_folder_pairs_sidecars_and_rejects_unaccounted_rows() {
    let f = preview_fixture().await;
    let dir = f.root.parent().unwrap().join("pairing");
    std::fs::create_dir(&dir).unwrap();
    for name in ["01.png", "02.png", "03.png"] {
        std::fs::copy(f.root.join("images/a.png"), dir.join(name)).unwrap();
    }
    let shared = dir.join("prompts.json");
    let write = |numbers: &[u32]| {
        let rows: Vec<_> = numbers
            .iter()
            .map(|n| {
                serde_json::json!({
                    "name": format!("shot {n}"), "prompt": format!("marker {n}")
                })
            })
            .collect();
        std::fs::write(&shared, serde_json::to_vec(&rows).unwrap()).unwrap();
    };
    std::fs::write(dir.join("01.txt"), "override").unwrap();
    write(&[3, 1, 2]);
    let preview = f.service.pick(TEST_PROJECT, dir.clone()).await.unwrap();
    let pairs: Vec<_> = preview
        .rows
        .iter()
        .map(|row| (row.first_frame.as_deref().unwrap(), row.prompt.as_str()))
        .collect();
    assert_eq!(
        pairs,
        [
            ("01.png", "override"),
            ("02.png", "marker 2"),
            ("03.png", "marker 3")
        ]
    );
    assert!(preview.warnings.iter().any(|w| w.contains("覆盖")));
    write(&[3, 2]);
    let preview = f.service.pick(TEST_PROJECT, dir.clone()).await.unwrap();
    assert_eq!(preview.rows[1].prompt, "marker 2");
    for numbers in [&[1, 2, 3, 4][..], &[2, 2], &[2, 4]] {
        write(numbers);
        let error = f.service.pick(TEST_PROJECT, dir.clone()).await.unwrap_err();
        assert_eq!(error.code, "INVALID_MANIFEST");
    }
    std::fs::write(&shared, r#"[{"prompt":"one"},{},{"prompt":"three"}]"#).unwrap();
    assert!(f.service.pick(TEST_PROJECT, dir.clone()).await.is_err());
    assert_eq!(count(&f.pool, "shots").await, 0);
    f.pool.close().await;
}

#[tokio::test]
async fn audit_script_overflow_is_not_truncated() {
    let f = preview_fixture().await;
    let dir = f.root.parent().unwrap().join("overflow");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(
        dir.join("prompts.json"),
        serde_json::to_vec(&vec!["a shot"; 501]).unwrap(),
    )
    .unwrap();
    let result = f.service.pick(TEST_PROJECT, dir).await;
    assert!(matches!(result, Err(e) if e.message.contains("500")));
    f.pool.close().await;
}

#[tokio::test]
async fn audit_large_unicode_manifest_round_trips_through_commit() {
    let f = preview_fixture().await;
    let path = f.root.join("manifest.json");
    let mut m = parse_manifest(&std::fs::read(&path).unwrap()).unwrap();
    let mut shot = m.shots[0].clone();
    shot.prompt = "镜".repeat(8000);
    m.shots = (0..45)
        .map(|i| {
            shot.id = Some(format!("id-{i}"));
            shot.name = Some(format!("scene-{i}"));
            shot.clone()
        })
        .collect();
    let bytes = serde_json::to_vec(&m).unwrap();
    assert!(bytes.len() > 1024 * 1024 && bytes.len() as u64 <= MAX_MANIFEST_BYTES);
    std::fs::write(path, bytes).unwrap();
    let preview = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(preview.valid_count, 45);
    let mut req = request(&preview, false);
    req.include_row_keys.truncate(1);
    let result = f.service.commit(req).await.unwrap();
    assert_eq!(result.outcome, "completed");
    let saved: String = sqlx::query_scalar(
        "SELECT prompt_text FROM shot_stage_prompts WHERE stage = 'video' AND shot_id = ?",
    )
    .bind(&result.created_shot_ids[0])
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(sha(saved.as_bytes()), sha(shot.prompt.as_bytes()));
    f.pool.close().await;
}

#[tokio::test]
async fn folder_auto_pairs_natural_sorted_images_with_prompts_txt_and_sidecar_txt() {
    let f = preview_fixture().await;
    let auto_dir = f.root.parent().unwrap().join("auto_storyboard");
    std::fs::create_dir_all(&auto_dir).unwrap();
    let png = std::fs::read(f.root.join("images/a.png")).unwrap();
    std::fs::write(auto_dir.join("1.png"), &png).unwrap();
    std::fs::write(auto_dir.join("2.png"), &png).unwrap();
    std::fs::write(auto_dir.join("10.png"), &png).unwrap();
    std::fs::write(auto_dir.join("2.txt"), "Sidecar prompt for shot two").unwrap();
    std::fs::write(
        auto_dir.join("prompts.txt"),
        "1. First prompt\n\n2. Tenth prompt",
    )
    .unwrap();

    let p = f
        .service
        .pick(TEST_PROJECT, auto_dir.clone())
        .await
        .unwrap();
    assert_eq!(p.format_source, "folder-auto");
    assert_eq!(p.shot_count, 3);
    assert_eq!(p.rows[0].first_frame.as_deref(), Some("1.png"));
    assert_eq!(p.rows[0].prompt, "First prompt");
    assert_eq!(p.rows[1].first_frame.as_deref(), Some("2.png"));
    assert_eq!(p.rows[1].prompt, "Sidecar prompt for shot two");
    assert_eq!(p.rows[2].first_frame.as_deref(), Some("10.png"));
    assert_eq!(p.rows[2].prompt, "Tenth prompt");

    // Rescan with REF2VA generator switches to Mode::Reference automatically and validates cleanly
    let fixture_manifest: Manifest =
        serde_json::from_slice(&std::fs::read(f.root.join("manifest.json")).unwrap()).unwrap();
    let ref_gen = &fixture_manifest.generators[&Mode::Reference];
    let p2 = f
        .service
        .rescan(&p.session_id, legacy_options(ref_gen, 1344, 768))
        .await
        .unwrap();
    assert_eq!(p2.valid_count, 3, "{:?}", p2.rows);
    assert_eq!(p2.rows[0].mode, Mode::Reference);
    assert_eq!(p2.rows[0].reference_count, 1);
    let committed = f.service.commit(request(&p2, false)).await.unwrap();
    assert_eq!(committed.outcome, "completed", "{committed:?}");
    assert_eq!(committed.created_shot_ids.len(), 3);

    // Empty folder still fails closed with FILE_NOT_FOUND
    let empty_dir = f.root.parent().unwrap().join("empty_storyboard");
    std::fs::create_dir_all(&empty_dir).unwrap();
    let err = f.service.pick(TEST_PROJECT, empty_dir).await.unwrap_err();
    assert_eq!(err.code, "FILE_NOT_FOUND");
    f.pool.close().await;
}
#[tokio::test]
async fn folder_auto_keeps_video_generator_software_controlled_and_preserves_shot_params() {
    let f = preview_fixture().await;
    let script_dir = f.root.parent().unwrap().join("smart_script_folder");
    std::fs::create_dir_all(&script_dir).unwrap();
    let png = std::fs::read(f.root.join("images/a.png")).unwrap();
    std::fs::write(script_dir.join("1.png"), &png).unwrap();
    std::fs::write(script_dir.join("2.png"), &png).unwrap();
    std::fs::write(script_dir.join("10.png"), &png).unwrap();
    std::fs::write(
        script_dir.join("prompts.txt"),
        "全局: 5s | 16:9 | 高清\n\n\
                 ## 镜01 多图参考\n\
                 参数: 6s | 9:16 | 参考图: 1.png, 2.png\n\
                 A woman walks through neon rain.\n\n\
                 ## 镜02 尝试用提示词切模式\n\
                 [4s 1280x720 文生 首帧:1.png 尾帧:2.png] Smooth camera glide.\n\n\
                 ## 镜10 标清顺配\n\
                 参数: 8秒 | 标清\n\
                 Wide scenic mountain vista.",
    )
    .unwrap();

    // Initial pick() uses ONE software-controlled video generator (Image fallback)
    // — prompt keywords ("参考图", "文生", "尾帧") NEVER switch the video generator.
    let p = f.service.pick(TEST_PROJECT, script_dir).await.unwrap();
    assert_eq!(p.format_source, "folder-auto");
    assert_eq!(p.shot_count, 3);
    assert_eq!(p.valid_count, 3, "{:?}", p.rows);
    assert!(p.rows.iter().all(|r| r.mode == Mode::Image), "{:?}", p.rows);
    assert!(
        p.warnings
            .iter()
            .any(|w| w.contains("视频生成器统一由软件控制")),
        "{:?}",
        p.warnings
    );

    // Per-shot duration & resolution hints from prompts.txt are still honored.
    assert_eq!(p.rows[0].name, "镜01 多图参考");
    assert_eq!(p.rows[0].duration_seconds, 6);
    assert_eq!((p.rows[0].width, p.rows[0].height), (768, 1344));
    assert_eq!(p.rows[0].first_frame.as_deref(), Some("1.png"));
    assert_eq!(p.rows[0].prompt, "A woman walks through neon rain.");

    assert_eq!(p.rows[1].name, "镜02 尝试用提示词切模式");
    assert_eq!(p.rows[1].duration_seconds, 4);
    assert_eq!((p.rows[1].width, p.rows[1].height), (1280, 736));
    assert_eq!(p.rows[1].first_frame.as_deref(), Some("1.png"));
    assert_eq!(p.rows[1].prompt, "Smooth camera glide.");

    assert_eq!(p.rows[2].name, "镜10 标清顺配");
    assert_eq!(p.rows[2].duration_seconds, 8);
    assert_eq!((p.rows[2].width, p.rows[2].height), (960, 544));
    assert_eq!(p.rows[2].first_frame.as_deref(), Some("10.png"));
    assert_eq!(p.rows[2].prompt, "Wide scenic mountain vista.");

    // Switching the video generator in software switches ALL rows to Reference mode
    // while preserving per-shot duration/resolution hints and multi-image references!
    let fixture_manifest: Manifest =
        serde_json::from_slice(&std::fs::read(f.root.join("manifest.json")).unwrap()).unwrap();
    let ref_gen = &fixture_manifest.generators[&Mode::Reference];
    let p_ref = f
        .service
        .rescan(&p.session_id, legacy_options(ref_gen, 1344, 768))
        .await
        .unwrap();
    assert_eq!(p_ref.valid_count, 3, "{:?}", p_ref.rows);
    assert!(p_ref.rows.iter().all(|r| r.mode == Mode::Reference));
    assert_eq!(p_ref.rows[0].reference_count, 2);
    assert_eq!(p_ref.rows[0].duration_seconds, 6);
    assert_eq!((p_ref.rows[0].width, p_ref.rows[0].height), (768, 1344));
    assert_eq!(p_ref.rows[1].reference_count, 2);
    assert_eq!(p_ref.rows[1].duration_seconds, 4);
    assert_eq!((p_ref.rows[1].width, p_ref.rows[1].height), (1280, 736));

    let committed = f.service.commit(request(&p_ref, true)).await.unwrap();
    assert_eq!(committed.outcome, "completed", "{committed:?}");
    assert_eq!(committed.created_shot_ids.len(), 3);
    assert!(committed.batch_id.is_some());
    f.pool.close().await;
}

#[test]
fn per_shot_generator_override_and_reference_audios_parse_cleanly() {
    let parsed = parse_manifest(br#"{
                "format": "ai-studio-shot-batch",
                "version": 1,
                "name": "Mixed H3 Flagship Batch",
                "generators": {
                    "reference": {"workflowVersionId": "wfv-cinema", "recipeId": "rcp-cinema"}
                },
                "shots": [
                    {
                        "name": "Shot 01 Drama",
                        "mode": "reference",
                        "prompt": "Slow dolly in on <Picture 1>.",
                        "references": ["images/hero.png"]
                    },
                    {
                        "name": "Shot 02 AudioLock Dialogue",
                        "mode": "reference",
                        "generator": {"workflowVersionId": "wfv-audiolock", "recipeId": "rcp-audiolock"},
                        "prompt": "<Picture 1> delivers dialogue synced to locked audio.",
                        "references": ["images/hero.png"],
                        "referenceAudios": ["audio/line02.wav"]
                    }
                ]
            }"#).expect("manifest with per-shot generator and referenceAudios should parse");
    assert_eq!(parsed.shots.len(), 2);
    assert!(parsed.shots[0].generator.is_none());
    assert_eq!(
        parsed.shots[1]
            .generator
            .as_ref()
            .map(|g| g.recipe_id.as_str()),
        Some("rcp-audiolock")
    );
    assert_eq!(parsed.shots[1].reference_audios, vec!["audio/line02.wav"]);
}

#[tokio::test]
async fn compensation_preserves_external_edits_and_existing_shot_bindings() {
    let f = preview_fixture().await;
    let journal = f.service.journal.as_ref().unwrap();
    let mut plan = ImportReservation::default();
    plan.shots = vec!["import-edited".to_owned(), "import-pristine".to_owned()];
    plan.entities
        .insert("role".to_owned(), "import-entity".to_owned());
    journal
        .begin(
            TEST_PROJECT,
            "import-audit-rollback",
            "manifest",
            "selection",
            &plan,
        )
        .await
        .unwrap();
    for (i, id) in ["import-edited", "import-pristine", "existing-shot"]
        .into_iter()
        .enumerate()
    {
        sqlx::query(
            "INSERT INTO shots (id, project_id, ordinal, name, prompt_text, created_at, updated_at)
                     VALUES (?, ?, ?, ?, '', 't0', 't0')",
        )
        .bind(id)
        .bind(TEST_PROJECT)
        .bind(i as i64)
        .bind(id)
        .execute(&f.pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO story_entities (id, project_id, kind, name, created_at, updated_at)
                 VALUES ('import-entity', ?, 'character', '角色', 't0', 't0')",
    )
    .bind(TEST_PROJECT)
    .execute(&f.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO shot_stage_prompts (shot_id, stage, prompt_text, updated_at)
                 VALUES ('import-edited', 'video', '用户编辑', 't0')",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO shot_story_entity_bindings (id, project_id, shot_id, entity_id, created_at, updated_at)
                 VALUES ('external-link', ?, 'existing-shot', 'import-entity', 't0', 't0')")
        .bind(TEST_PROJECT).execute(&f.pool).await.unwrap();
    use crate::application::folder_import_journal::OwnedImportResource::{Entity, Shot};
    assert!(!journal
        .delete_pristine(TEST_PROJECT, "import-audit-rollback", Shot, "import-edited")
        .await
        .unwrap());
    assert!(!journal
        .delete_pristine(
            TEST_PROJECT,
            "import-audit-rollback",
            Entity,
            "import-entity"
        )
        .await
        .unwrap());
    assert!(journal
        .delete_pristine(
            TEST_PROJECT,
            "import-audit-rollback",
            Shot,
            "import-pristine"
        )
        .await
        .unwrap());
    assert_eq!(
        sqlx::query_scalar::<_, String>(
            "SELECT prompt_text FROM shot_stage_prompts WHERE shot_id='import-edited'"
        )
        .fetch_one(&f.pool)
        .await
        .unwrap(),
        "用户编辑"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM shot_story_entity_bindings WHERE id='external-link'"
        )
        .fetch_one(&f.pool)
        .await
        .unwrap(),
        1
    );
    f.pool.close().await;
}

#[tokio::test]
async fn compensating_asset_delete_preserves_edited_asset() {
    let f = preview_fixture().await;
    let preview = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let result = f.service.commit(request(&preview, false)).await.unwrap();
    let id = crate::domain::AssetId::parse(&result.imported_asset_ids[0]).unwrap();
    // Use the actual asset adapter. The import's initial write is already done.
    let journal = f.service.journal.as_ref().unwrap();
    let mut plan = ImportReservation::default();
    plan.assets.insert("sample.png".into(), id.to_string());
    journal
        .begin(
            TEST_PROJECT,
            "import-assets-audit",
            "asset-audit-manifest",
            "selection",
            &plan,
        )
        .await
        .unwrap();
    sqlx::query("UPDATE assets SET name='用户重命名' WHERE id=?")
        .bind(id.as_str())
        .execute(&f.pool)
        .await
        .unwrap();
    let repo =
        crate::infrastructure::database::repositories::SqliteAssetRepository::new(f.pool.clone());
    use crate::application::ports::AssetRepository;
    let result = crate::application::folder_import_journal::as_import_author(
        "import-assets-audit",
        repo.delete_by_ids(TEST_PROJECT, std::slice::from_ref(&id)),
    )
    .await
    .unwrap_err();
    assert!(result.to_string().contains("后续编辑"));
    assert_eq!(
        repo.find_by_id(&id).await.unwrap().unwrap().name,
        "用户重命名"
    );
    f.pool.close().await;
}

#[tokio::test]
async fn older_manifest_blocker_is_prioritized_and_all_pending_imports_can_be_paged() {
    let f = preview_fixture().await;
    let preview = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let journal = f.service.journal.as_ref().unwrap();
    for i in 0..22 {
        let manifest = if i == 0 {
            preview.manifest_sha256.clone()
        } else {
            format!("other-manifest-{i}")
        };
        let id = format!("import-{i:02}");
        journal
            .begin(
                TEST_PROJECT,
                &id,
                &manifest,
                "selection",
                &ImportReservation::default(),
            )
            .await
            .unwrap();
        sqlx::query("UPDATE folder_batch_import_operations SET created_at=? WHERE id=?")
            .bind(format!("2026-01-{:02}T00:00:00Z", i + 1))
            .bind(id)
            .execute(&f.pool)
            .await
            .unwrap();
    }
    let before = f
        .service
        .unfinished_imports(TEST_PROJECT, None, None)
        .await
        .unwrap();
    assert_eq!(before.len(), 20);
    assert!(before.iter().all(|op| op.id != "import-00"));
    let preview = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(preview.unfinished_imports[0].id, "import-00");
    let tail = before.last().unwrap();
    journal.acknowledge(TEST_PROJECT, &tail.id).await.unwrap();
    let next = f
        .service
        .unfinished_imports(TEST_PROJECT, Some(&tail.id), None)
        .await
        .unwrap();
    assert_eq!(
        next.into_iter().map(|op| op.id).collect::<Vec<_>>(),
        ["import-01", "import-00"]
    );
    f.pool.close().await;
}

// Four foreign Ref2VA rows, no local IDs embedded in the input, plus an
// optional valid per-shot override that must not be changed by the repair.
fn foreign_reference_manifest(f: &PreviewFixture, local_override: bool) -> (Manifest, Generator) {
    let path = f.root.join("manifest.json");
    let mut m = parse_manifest(&std::fs::read(&path).unwrap()).unwrap();
    let local = m.generators[&Mode::Reference].clone();
    let foreign = Generator {
        workflow_version_id: "wfv_foreign".into(),
        recipe_id: "rcp_foreign".into(),
    };
    m.generators.insert(Mode::Reference, foreign);
    m.shots = vec![m.shots[1].clone(); 4];
    m.shot_order = Some(ManifestShotOrder::Manifest);
    for (i, shot) in m.shots.iter_mut().enumerate() {
        shot.id = Some(format!("S{:02}", 4 - i));
        shot.name = shot.id.clone();
        shot.duration_seconds = Some([8, 8, 9, 9][i]);
        if i == 3 && local_override {
            shot.generator = Some(local.clone());
        }
    }
    std::fs::write(&path, serde_json::to_vec(&m).unwrap()).unwrap();
    (m, local)
}

fn remap_options(view: &Preview, pair: &Generator) -> PreviewOptions {
    let key = view.rows[0].rebind_key.clone().unwrap();
    let selection = legacy_options(pair, 0, 0).legacy.unwrap().selection_ref;
    serde_json::from_value(serde_json::json!({"generatorRebindings":{(key):selection}})).unwrap()
}

#[tokio::test]
async fn cross_library_reference_rebind_is_explicit_session_only_and_rechecked_before_writes() {
    let f = preview_fixture().await;
    let (m, local) = foreign_reference_manifest(&f, false);
    let first = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!((first.valid_count, first.error_count), (0, 4));
    let key = first.rows[0].rebind_key.clone().unwrap();
    assert_eq!(key.len(), 64);
    assert!(first
        .rows
        .iter()
        .all(|r| r.rebind_key.as_ref() == Some(&key)
            && r.errors.iter().any(|e| e.code == "GENERATOR_UNAVAILABLE")));
    let opts = remap_options(&first, &local);
    let fixed = f
        .service
        .rescan(&first.session_id, opts.clone())
        .await
        .unwrap();
    assert_eq!(
        (fixed.valid_count, fixed.error_count),
        (4, 0),
        "{:?}",
        fixed.rows
    );
    assert_eq!(first.manifest_sha256, fixed.manifest_sha256);
    assert_eq!(fixed.preview_version, 2);
    for (a, b) in first.rows.iter().zip(&fixed.rows) {
        assert_eq!(a.row_key, b.row_key);
        assert_eq!(a.name, b.name);
        assert_eq!(a.prompt, b.prompt);
        assert_eq!(a.reference_preview, b.reference_preview);
        assert_eq!(a.duration_seconds, b.duration_seconds);
        assert_eq!(b.rebind_key.as_ref(), Some(&key));
        assert_eq!(
            b.rebound_selection_ref.as_ref(),
            opts.generator_rebindings.get(&key)
        );
        assert_eq!(b.generator.as_ref().unwrap().recipe_id, local.recipe_id);
    }
    assert_eq!(count(&f.pool, "shots").await, 0);
    assert_eq!(count(&f.pool, "assets").await, 0);
    assert_eq!(
        f.service
            .commit(request(&first, false))
            .await
            .unwrap_err()
            .code,
        "STALE_PREVIEW"
    );
    let result = f.service.commit(request(&fixed, true)).await.unwrap();
    assert_eq!(result.outcome, "completed", "{result:?}");
    assert_eq!(result.item_count, 4);
    let pinned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM shot_stage_configs WHERE workflow_version_id=? AND recipe_id=?",
    )
    .bind(&local.workflow_version_id)
    .bind(&local.recipe_id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(pinned, 4);
    assert_eq!(count(&f.pool, "project_workflow_bindings").await, 0);
    assert_no_execution(&f.pool).await;
    assert_eq!(
        std::fs::read(f.root.join("manifest.json")).unwrap(),
        serde_json::to_vec(&m).unwrap()
    );
    f.pool.close().await;
}

#[tokio::test]
async fn manifest_rebind_cannot_replace_valid_rows_or_bypass_mode_or_scope() {
    let f = preview_fixture().await;
    let (m, local) = foreign_reference_manifest(&f, true);
    let first = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(first.valid_count, 1);
    assert!(first.rows[3].rebind_key.is_none());
    let opts = remap_options(&first, &local);
    let other = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    assert_eq!(
        f.service
            .rescan(&other.session_id, opts.clone())
            .await
            .unwrap_err()
            .code,
        "STALE_PREVIEW"
    );
    let wrong = remap_options(&first, &m.generators[&Mode::FirstLast]);
    let invalid = f.service.rescan(&first.session_id, wrong).await.unwrap();
    assert_eq!(invalid.valid_count, 1);
    assert!(invalid.rows[0]
        .errors
        .iter()
        .any(|e| e.code == "MODE_MISMATCH"));
    assert!(invalid.rows[0].rebound_selection_ref.is_none());
    let fixed = f
        .service
        .rescan(&first.session_id, opts.clone())
        .await
        .unwrap();
    assert_eq!(fixed.valid_count, 4);
    assert!(fixed.rows[3].rebind_key.is_none());
    assert!(fixed.rows[3].rebound_selection_ref.is_none());
    let mut too_many = PreviewOptions::default();
    too_many.generator_rebindings = (0..=MAX_SHOTS)
        .map(|i| (format!("{i:064x}"), "x".into()))
        .collect();
    assert_eq!(
        f.service
            .rescan(&first.session_id, too_many)
            .await
            .unwrap_err()
            .code,
        "INVALID_MANIFEST"
    );
    let mut invalid_ref = opts.clone();
    *invalid_ref
        .generator_rebindings
        .values_mut()
        .next()
        .unwrap() = "x".repeat(9000);
    assert_eq!(
        f.service
            .rescan(&first.session_id, invalid_ref)
            .await
            .unwrap_err()
            .code,
        "GENERATOR_UNAVAILABLE"
    );
    let mut edited = m;
    edited.shots[0].prompt.push_str(" edited");
    std::fs::write(
        f.root.join("manifest.json"),
        serde_json::to_vec(&edited).unwrap(),
    )
    .unwrap();
    assert_eq!(
        f.service
            .rescan(&first.session_id, opts)
            .await
            .unwrap_err()
            .code,
        "STALE_PREVIEW"
    );
    assert_eq!(count(&f.pool, "shots").await, 0);
    f.pool.close().await;
}

#[tokio::test]
async fn manifest_rebind_rejects_late_disable_of_verified_target() {
    struct Disabled;
    #[async_trait::async_trait]
    impl NewGenerationAdmission for Disabled {
        async fn is_available_for_new_generation(
            &self,
            _: &str,
            _: &str,
        ) -> Result<bool, crate::application::ports::RepositoryError> {
            Ok(false)
        }
        async fn inspect_for_new_generation(
            &self,
            version: &str,
            _: &str,
        ) -> Result<
            crate::application::workflow_registry_service::WorkflowAvailabilityInspection,
            crate::application::ports::RepositoryError,
        > {
            Ok(
                crate::application::workflow_registry_service::WorkflowAvailabilityInspection {
                    available: false,
                    reasons: vec![if version == "ref-version" {
                        "VERSION_DISABLED"
                    } else {
                        "WORKFLOW_VERSION_NOT_FOUND"
                    }
                    .to_owned()],
                },
            )
        }
    }
    let mut f = preview_fixture().await;
    let (_, local) = foreign_reference_manifest(&f, false);
    let first = f.service.pick(TEST_PROJECT, f.root.clone()).await.unwrap();
    let opts = remap_options(&first, &local);
    let fixed = f.service.rescan(&first.session_id, opts).await.unwrap();
    f.service.admission = Arc::new(Disabled);
    let denied = f.service.commit(request(&fixed, true)).await.unwrap_err();
    assert_eq!(denied.code, "GENERATOR_UNAVAILABLE");
    assert!(denied.message.contains("停用"));
    let reset = f
        .service
        .rescan(&first.session_id, PreviewOptions::default())
        .await
        .unwrap();
    assert!(reset.rows[0].errors[0].message.contains("另一资料库"));
    assert_eq!(count(&f.pool, "shots").await, 0);
    assert_eq!(count(&f.pool, "assets").await, 0);
    assert_no_execution(&f.pool).await;
    f.pool.close().await;
}
