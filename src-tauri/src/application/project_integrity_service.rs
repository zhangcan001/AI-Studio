use crate::application::{
    ports::{inspect_asset_read_path, AssetReadInspection, RepositoryError},
    product::error::ProductError,
};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IntegrityQuery {
    pub project_id: String,
    pub kind: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrityFinding {
    pub kind: String,
    pub record_id: String,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrityPage {
    pub project_id: String,
    pub items: Vec<IntegrityFinding>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    version: u8,
    project_id: String,
    filter: Option<String>,
    kind: String,
    record_id: String,
}

// Internal values only, never serialized in the integrity response.
pub struct IntegrityAssetCandidate {
    pub id: String,
    pub root_path: String,
    pub storage_path: String,
}

#[async_trait::async_trait]
pub trait ProjectIntegrityRepository: Send + Sync {
    async fn project_exists(&self, project_id: &str) -> Result<bool, RepositoryError>;
    async fn asset_candidates(
        &self,
        project_id: &str,
        after_id: Option<&str>,
        limit: u32,
    ) -> Result<Vec<IntegrityAssetCandidate>, RepositoryError>;
    async fn findings(
        &self,
        project_id: &str,
        filter: Option<&str>,
        after: Option<(&str, &str)>,
        limit: u32,
    ) -> Result<Vec<IntegrityFinding>, RepositoryError>;
}

pub async fn project_integrity_page(
    repo: &dyn ProjectIntegrityRepository,
    request: IntegrityQuery,
) -> Result<IntegrityPage, ProductError> {
    let IntegrityQuery {
        project_id,
        kind,
        cursor,
        limit,
    } = request;
    let invalid = || {
        ProductError::new(
            "INVALID_INPUT",
            "一致性报告的项目、筛选或游标无效，请从第一页重新读取。",
            None,
        )
    };
    crate::domain::validate_project_id(&project_id).map_err(|_| invalid())?;
    let safe_kind = |value: &str| {
        !value.is_empty()
            && value.len() <= 65
            && value
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte == b'_')
    };
    if kind.as_deref().is_some_and(|kind| !safe_kind(kind)) {
        return Err(invalid());
    }
    let cursor = cursor
        .map(|value| {
            if value.len() > 3072 {
                return Err(invalid());
            }
            let parsed: Cursor = serde_json::from_str(&value).map_err(|_| invalid())?;
            if parsed.version != 1
                || parsed.project_id != project_id
                || parsed.filter != kind
                || !safe_kind(&parsed.kind)
                || parsed.record_id.is_empty()
                || parsed.record_id.len() > 512
            {
                return Err(invalid());
            }
            Ok(parsed)
        })
        .transpose()?;
    let limit = limit.unwrap_or(30).clamp(1, 100);
    if !repo
        .project_exists(&project_id)
        .await
        .map_err(ProductError::internal)?
    {
        return Err(ProductError::new("NOT_FOUND", "找不到要核查的项目。", None));
    }
    // A media scan bounds filesystem work even if a page has zero findings.
    // The cursor advances by asset inspected, not by number of failures.
    if kind.as_deref() == Some("ASSET_FILE") {
        if cursor.as_ref().is_some_and(|c| c.kind != "ASSET_FILE") {
            return Err(invalid());
        }
        let mut candidates = repo
            .asset_candidates(
                &project_id,
                cursor.as_ref().map(|c| c.record_id.as_str()),
                limit + 1,
            )
            .await
            .map_err(ProductError::internal)?;
        let next_cursor = if candidates.len() > limit as usize {
            candidates.truncate(limit as usize);
            Some(
                serde_json::to_string(&Cursor {
                    version: 1,
                    project_id: project_id.clone(),
                    filter: kind,
                    kind: "ASSET_FILE".into(),
                    record_id: candidates
                        .last()
                        .expect("bounded page is nonempty")
                        .id
                        .clone(),
                })
                .map_err(ProductError::internal)?,
            )
        } else {
            None
        };
        let items = tokio::task::spawn_blocking(move || {
            candidates
                .into_iter()
                .filter_map(|asset| {
                    let kind = match inspect_asset_read_path(
                        Path::new(&asset.root_path),
                        Path::new(&asset.storage_path),
                    ) {
                        AssetReadInspection::Present { .. } => return None,
                        AssetReadInspection::Missing => "ASSET_FILE_MISSING",
                        AssetReadInspection::Unreadable => "ASSET_FILE_UNREADABLE",
                        AssetReadInspection::UnsafePath => "ASSET_FILE_UNSAFE",
                    };
                    Some(IntegrityFinding {
                        kind: kind.into(),
                        record_id: asset.id,
                    })
                })
                .collect()
        })
        .await
        .map_err(ProductError::internal)?;
        return Ok(IntegrityPage {
            project_id,
            items,
            next_cursor,
        });
    }
    let mut items = repo
        .findings(
            &project_id,
            kind.as_deref(),
            cursor
                .as_ref()
                .map(|c| (c.kind.as_str(), c.record_id.as_str())),
            limit + 1,
        )
        .await
        .map_err(ProductError::internal)?;
    let next_cursor = if items.len() > limit as usize {
        items.truncate(limit as usize);
        let last = items.last().expect("bounded page is nonempty");
        Some(
            serde_json::to_string(&Cursor {
                version: 1,
                project_id: project_id.clone(),
                filter: kind,
                kind: last.kind.clone(),
                record_id: last.record_id.clone(),
            })
            .map_err(ProductError::internal)?,
        )
    } else {
        None
    };
    Ok(IntegrityPage {
        project_id,
        items,
        next_cursor,
    })
}
