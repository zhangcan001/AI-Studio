use super::tests::{
    exact_package, w18_restore_archive, ExactBindingRepository, ExactClock, ExactComfyAdapter,
    ExactRunRepository, EXACT_RECIPE_A_YAML, EXACT_RECIPE_B_YAML,
};
use super::*;
use crate::{
    application::{
        builtin_runtime_packages::embedded_package, ports::WorkflowRecipePromotionRepository,
        workflow_file_service::WorkflowFileService,
    },
    infrastructure::{
        database::{
            initialize, SqliteWorkflowLibraryRepository, SqliteWorkflowRecipePromotionRepository,
            SqliteWorkflowRecipeRuntimeStateRepository, SqliteWorkflowRuntimeArtifactRepository,
            SqliteWorkflowRuntimeRepository, SqliteWorkflowRuntimeStateRepository,
        },
        filesystem::{
            FileSystemWorkflowFileStore, FileSystemWorkflowLibrarySource,
            FileSystemWorkflowPackageStore,
        },
    },
};
use chrono::Utc;
use serde_json::json;
use std::path::Path;

async fn library(
    home: &Path,
    pool: &sqlx::SqlitePool,
    object_info: Value,
) -> WorkflowLifecycleService {
    std::fs::create_dir_all(home.join("library")).unwrap();
    let source = Arc::new(FileSystemWorkflowLibrarySource::new(home.join("library")));
    let store = Arc::new(FileSystemWorkflowPackageStore::new(
        home.join("library"),
        home.join("staging"),
    ));
    let runtime = Arc::new(SqliteWorkflowRuntimeRepository::new(pool.clone()));
    let states = Arc::new(SqliteWorkflowRuntimeStateRepository::new(pool.clone()));
    let clock = Arc::new(ExactClock);
    let lib = Arc::new(WorkflowLibraryService::new(
        source.clone(),
        Arc::new(SqliteWorkflowLibraryRepository::new(pool.clone())),
        clock.clone(),
    ));
    let onboarding = Arc::new(
        WorkflowOnboardingService::new(
            source.clone(),
            Arc::new(ExactComfyAdapter { object_info }),
            lib.clone(),
            Arc::new(ExactRunRepository),
            store.clone(),
            clock.clone(),
        )
        .with_runtime_state(runtime.clone(), states.clone()),
    );
    let registry = crate::application::workflow_registry_service::WorkflowRegistryService::new(
        runtime.clone(),
        states.clone(),
        Arc::new(ExactBindingRepository::one("unrelated", false)),
        clock.clone(),
    )
    .with_registry_repository(Arc::new(
        crate::infrastructure::database::SqliteWorkflowRegistryRepository::new(pool.clone()),
    ))
    .with_runtime_artifact_repository(Arc::new(SqliteWorkflowRuntimeArtifactRepository::new(
        pool.clone(),
    )))
    .with_recipe_runtime_state_repository(Arc::new(
        SqliteWorkflowRecipeRuntimeStateRepository::new(pool.clone()),
    ))
    .with_recipe_promotion_repository(Arc::new(SqliteWorkflowRecipePromotionRepository::new(
        pool.clone(),
    )))
    .with_package_store(store.clone());
    WorkflowLifecycleService::new(source, lib, onboarding, runtime, states, store, clock)
        .with_install_registry(Arc::new(registry))
        .with_recipe_runtime_state_repository(Arc::new(
            SqliteWorkflowRecipeRuntimeStateRepository::new(pool.clone()),
        ))
        .with_runtime_artifact_repository(Arc::new(SqliteWorkflowRuntimeArtifactRepository::new(
            pool.clone(),
        )))
}

fn ready() -> Value {
    json!({"TestNode":{"input":{"required":{"mode":[["bad"]]}}},
        "SaveImage":{"output":["IMAGE"],"output_node":true,"input":{"required":{}}}})
}

fn package(recipe_version: &str, recipe: &str) -> WorkflowPackageBytes {
    let files = exact_package("test", recipe_version, recipe);
    WorkflowPackageBytes::new(
        files.manifest_yaml.into_bytes(),
        files.recipe_yaml.into_bytes(),
        files.workflow_json.into_bytes(),
    )
}

#[tokio::test]
async fn direct_install_offline_reuse_then_explicit_ready_recheck_respects_archive() {
    let tmp = tempfile::tempdir().unwrap();
    let pool = initialize(&tmp.path().join("app.db")).await.unwrap();
    let offline = library(tmp.path(), &pool, Value::Null).await;
    let original = offline
        .install_package(w18_restore_archive())
        .await
        .unwrap();
    assert_eq!(original.capability, "COMFY_OFFLINE");
    assert!(!original.enabled && !original.runnable && original.can_recheck);
    let id = &original.workflow_version_id;
    let recipe = &original.recipe_id;
    let connected = library(tmp.path(), &pool, ready()).await;
    assert_eq!(connected.library_service.sync().await.unwrap().reused, 1);
    let repeated = connected
        .install_package(w18_restore_archive())
        .await
        .unwrap();
    assert_eq!(repeated.status, "ALREADY_INSTALLED");
    assert_eq!(&repeated.recipe_id, recipe);
    assert!(!repeated.enabled && !repeated.runnable);
    let restored = connected
        .recheck_installed_package(id, recipe)
        .await
        .unwrap();
    assert!(
        !restored.runnable && restored.enabled && restored.capability == "READY",
        "{restored:?}"
    );
    connected.set_enabled(id, false).await.unwrap();
    assert!(
        !connected
            .install_package(w18_restore_archive())
            .await
            .unwrap()
            .enabled
    );
    connected
        .state_repository
        .set_archived(id, true, false, Some(Utc::now()), Utc::now())
        .await
        .unwrap();
    let archived = connected
        .recheck_installed_package(id, recipe)
        .await
        .unwrap();
    assert!(!archived.can_recheck && !archived.runnable && !archived.enabled);
    pool.close().await;
}

#[tokio::test]
async fn direct_install_second_recipe_preserves_default_and_rejects_conflicts() {
    let tmp = tempfile::tempdir().unwrap();
    let pool = initialize(&tmp.path().join("app.db")).await.unwrap();
    let service = library(tmp.path(), &pool, ready()).await;
    let a = service
        .install_package(w18_restore_archive())
        .await
        .unwrap();
    assert!(!a.runnable && a.enabled && a.capability == "READY", "{a:?}");
    let other = package("2.0.0", EXACT_RECIPE_B_YAML);
    let missing = library(tmp.path(), &pool, json!({})).await;
    let error = missing
        .install_package(build_archive(&other).unwrap())
        .await
        .unwrap_err();
    assert_eq!(error.code(), "RECIPE_DEPENDENCIES_NOT_READY");
    let b = service
        .install_package(build_archive(&other).unwrap())
        .await
        .unwrap();
    assert!(!b.runnable && b.enabled && b.capability == "READY");
    assert_eq!(a.workflow_version_id, b.workflow_version_id);
    assert_ne!(a.recipe_id, b.recipe_id);
    let promotions = SqliteWorkflowRecipePromotionRepository::new(pool.clone())
        .list()
        .await
        .unwrap();
    assert_eq!(promotions[0].recipe_id, a.recipe_id);
    for (view, expected) in [
        (&a, package("1.0.0", EXACT_RECIPE_A_YAML)),
        (&b, other.clone()),
    ] {
        let zip = service
            .export_recipe_package(&view.workflow_version_id, &view.recipe_id)
            .await
            .unwrap();
        assert_eq!(parse_archive(&zip.bytes).unwrap(), expected);
        assert_eq!(
            service.install_package(zip.bytes).await.unwrap().recipe_id,
            view.recipe_id
        );
    }
    let mut changed = other.clone();
    changed.workflow_api_json.push(b' ');
    assert_eq!(
        service
            .install_package(build_archive(&changed).unwrap())
            .await
            .unwrap_err()
            .code(),
        "PACKAGE_ID_CONFLICT"
    );
    let mut changed = other.clone();
    changed.recipe_yaml.push(b'\n');
    assert_eq!(
        service
            .install_package(build_archive(&changed).unwrap())
            .await
            .unwrap_err()
            .code(),
        "RECIPE_VERSION_CONFLICT"
    );
    assert_eq!(
        std::fs::read_dir(tmp.path().join("library"))
            .unwrap()
            .count(),
        2
    );
    assert_eq!(service.library_service.sync().await.unwrap().reused, 2);
    pool.close().await;
}

#[tokio::test]
async fn direct_install_pika_six_step_bytes_cross_library_round_trip_and_hash_check() {
    let tmp = tempfile::tempdir().unwrap();
    let pa = initialize(&tmp.path().join("a.db")).await.unwrap();
    let pb = initialize(&tmp.path().join("b.db")).await.unwrap();
    let name = "minimax_h3_reference_pika_flex_6step_1_0_0";
    let pika = embedded_package(name).unwrap();
    let original = library(&tmp.path().join("a"), &pa, json!({})).await;
    let stage = format!("onb_{}", uuid::Uuid::new_v4());
    original.package_store.stage(&stage, &pika).await.unwrap();
    original
        .package_store
        .publish_atomic(&stage, name)
        .await
        .unwrap();
    assert_eq!(original.library_service.sync().await.unwrap().inserted, 1);
    let version = original
        .runtime_repository
        .list_versions()
        .await
        .unwrap()
        .remove(0);
    let recipe = &version.recipes[0];
    let export = original
        .export_recipe_package(&version.workflow_version_id, &recipe.recipe_id)
        .await
        .unwrap();
    assert_eq!(parse_archive(&export.bytes).unwrap(), pika);
    let files = WorkflowFileService::new(Arc::new(FileSystemWorkflowFileStore));
    let path = tmp.path().join(&export.file_name);
    files.write_archive(&path, &export.bytes).await.unwrap();
    let same = original
        .install_package(files.read_archive(&path).await.unwrap())
        .await
        .unwrap();
    assert_eq!(same.status, "ALREADY_INSTALLED");
    assert_eq!(same.package_name, name);
    assert_eq!(same.recipe_id, recipe.recipe_id);
    assert!(!same.runnable && same.enabled);
    let destination = library(&tmp.path().join("b"), &pb, json!({})).await;
    let dest = destination
        .install_package(files.read_archive(&path).await.unwrap())
        .await
        .unwrap();
    assert_eq!(dest.status, "INSTALLED");
    assert_ne!(dest.recipe_id, same.recipe_id);
    assert_ne!(dest.workflow_version_id, same.workflow_version_id);
    assert!(!dest.runnable && !dest.enabled, "{dest:?}");
    assert_eq!(
        destination
            .package_store
            .read_runtime(&dest.package_name)
            .await
            .unwrap(),
        pika
    );
    // Feed the application's real capability checker the installed graph's
    // node classes without contacting a live server or submitting a job.
    let graph: Value = serde_json::from_slice(&pika.workflow_api_json).unwrap();
    let mut schema = json!({});
    for node in graph.as_object().unwrap().values() {
        let kind = node["class_type"].as_str().unwrap();
        schema[kind] = if kind == "SaveVideo" {
            json!({"input":{"required":{"video":["VIDEO",{}]}},"output":["VIDEO"],"output_node":true})
        } else {
            json!({"input":{"required":{}},"output_node":false})
        };
    }
    let live = library(&tmp.path().join("b"), &pb, schema.clone()).await;
    let active = live
        .recheck_installed_package(&dest.workflow_version_id, &dest.recipe_id)
        .await
        .unwrap();
    assert!(active.runnable && active.enabled, "{active:?}");
    let product = library(&tmp.path().join("a"), &pa, schema).await;
    let reused = product.install_package(export.bytes.clone()).await.unwrap();
    assert!(
        reused.runnable && reused.enabled && reused.status == "ALREADY_INSTALLED",
        "{reused:?}"
    );
    let (_, info) = super::parse_archive_contents(&export.bytes).unwrap();
    let mut changed = pika.clone();
    changed.recipe_yaml.push(b'\n');
    let modified = super::build_archive_with_info(&changed, &info.unwrap()).unwrap();
    assert_eq!(
        destination
            .install_package(modified)
            .await
            .unwrap_err()
            .code(),
        "PACKAGE_HASH_MISMATCH"
    );
    assert_eq!(
        destination
            .runtime_repository
            .list_versions()
            .await
            .unwrap()
            .len(),
        1
    );
    pa.close().await;
    pb.close().await;
}
