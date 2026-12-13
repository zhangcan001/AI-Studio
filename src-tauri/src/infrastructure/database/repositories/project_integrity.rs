use super::map_sqlx_error;
use crate::application::{
    ports::RepositoryError,
    project_integrity_service::{
        IntegrityAssetCandidate, IntegrityFinding, ProjectIntegrityRepository,
    },
};
use sqlx::SqlitePool;

pub struct SqliteProjectIntegrityRepository {
    pool: SqlitePool,
}
impl SqliteProjectIntegrityRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}
#[async_trait::async_trait]
impl ProjectIntegrityRepository for SqliteProjectIntegrityRepository {
    async fn project_exists(&self, project_id: &str) -> Result<bool, RepositoryError> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM projects WHERE id=?)")
            .bind(project_id)
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx_error)
    }

    async fn asset_candidates(
        &self,
        project_id: &str,
        after_id: Option<&str>,
        limit: u32,
    ) -> Result<Vec<IntegrityAssetCandidate>, RepositoryError> {
        let rows: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT a.id,p.root_path,a.storage_path FROM assets a JOIN projects p ON p.id=a.project_id
              WHERE a.project_id=?1 AND a.id>COALESCE(?2,'') ORDER BY a.id LIMIT ?3")
            .bind(project_id).bind(after_id).bind(i64::from(limit.min(101)))
            .fetch_all(&self.pool).await.map_err(map_sqlx_error)?;
        Ok(rows
            .into_iter()
            .map(|(id, root_path, storage_path)| IntegrityAssetCandidate {
                id,
                root_path,
                storage_path,
            })
            .collect())
    }

    async fn findings(
        &self,
        project_id: &str,
        filter: Option<&str>,
        after: Option<(&str, &str)>,
        limit: u32,
    ) -> Result<Vec<IntegrityFinding>, RepositoryError> {
        let rows: Vec<(String, String)> = sqlx::query_as(include_str!("project_integrity.sql"))
            .bind(project_id)
            .bind(filter)
            .bind(after.map(|p| p.0))
            .bind(after.map(|p| p.1))
            .bind(i64::from(limit.min(101)))
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_error)?;
        Ok(rows
            .into_iter()
            .map(|(kind, record_id)| IntegrityFinding { kind, record_id })
            .collect())
    }
}
