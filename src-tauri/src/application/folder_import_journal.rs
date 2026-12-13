//! Durable intent for a folder import. This never dispatches or resumes work.
use crate::application::ports::RepositoryError;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, future::Future};
tokio::task_local! { static IMPORT_WRITE_OWNER: String; }

pub(crate) async fn as_import_author<T>(id: &str, action: impl Future<Output = T>) -> T {
    IMPORT_WRITE_OWNER.scope(id.to_owned(), action).await
}

pub(crate) fn import_write_owner() -> Option<String> {
    IMPORT_WRITE_OWNER.try_with(Clone::clone).ok()
}

#[derive(Clone, Copy)]
pub(crate) enum OwnedImportResource {
    Shot,
    Entity,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ImportReservation {
    pub assets: BTreeMap<String, String>,
    pub entities: BTreeMap<String, String>,
    pub shots: Vec<String>,
    pub batch_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnfinishedFolderImport {
    pub id: String,
    pub manifest_sha256: String,
    pub stage: String,
    pub status: String,
    pub shots: Vec<ImportRecoveryResource>,
    pub entities: Vec<ImportRecoveryResource>,
    pub assets: Vec<ImportRecoveryResource>,
    pub batch: Option<ImportRecoveryResource>,
    pub unverified_files: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportRecoveryResource {
    pub id: String,
    pub name: String,
}

#[async_trait]
pub(crate) trait FolderImportJournal: Send + Sync {
    async fn begin(
        &self,
        project: &str,
        id: &str,
        manifest: &str,
        selection: &str,
        reserved: &ImportReservation,
    ) -> Result<(), RepositoryError>;
    async fn delete_pristine(
        &self,
        project: &str,
        operation: &str,
        kind: OwnedImportResource,
        id: &str,
    ) -> Result<bool, RepositoryError>;
    async fn advance(&self, project: &str, id: &str, stage: &str) -> Result<(), RepositoryError>;
    async fn finish(
        &self,
        project: &str,
        id: &str,
        outcome: &str,
        receipt: &str,
    ) -> Result<(), RepositoryError>;
    async fn unfinished(
        &self,
        project: &str,
        after_id: Option<&str>,
        manifest: Option<&str>,
    ) -> Result<Vec<UnfinishedFolderImport>, RepositoryError>;
    async fn acknowledge(&self, project: &str, id: &str) -> Result<(), RepositoryError>;
}
