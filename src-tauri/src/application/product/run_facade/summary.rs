//! Bounded product display, not execution authority.
use super::*;
use crate::application::ports::RepositoryError;

pub const RUN_PAGE_COVERAGE: &str = "RECENT_50_TASKS_AND_PRODUCTION_WITH_UNARCHIVED_QUEUES_V1";

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    #[serde(rename = "ref")]
    pub run_ref: RunRef,
    pub project_id: String,
    pub title: String,
    pub status: &'static str,
    pub start_disposition: Option<&'static str>,
    pub updated_at: String,
    pub progress: RunProgress,
    pub result_count: usize,
    pub error_summary: Option<&'static str>,
    pub integrity: &'static str,
    #[serde(skip_serializing)]
    pub live_task_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunPageRequest {
    pub project_id: String,
    #[serde(default)]
    pub filter: RunListFilter,
    pub keyword: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSummaryPage {
    pub items: Vec<RunSummary>,
    pub next_cursor: Option<String>,
    pub coverage: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunActivitySummary {
    pub total: usize,
    pub items: Vec<RunSummary>,
    pub primary_task_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunSummaryOrderKey {
    pub updated_at: String,
    pub source_rank: u8,
    pub id: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PageCursor {
    coverage: String,
    project_id: String,
    filter: RunListFilter,
    keyword: String,
    last: RunSummaryOrderKey,
}

#[derive(Default)]
pub struct RunSummaryQuery {
    pub project_id: String,
    pub filter: RunListFilter,
    pub keyword: String,
    pub last: Option<RunSummaryOrderKey>,
    pub activity: bool,
    pub limit: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShotRunStateRequest {
    pub project_id: String,
    pub shot_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotRunState {
    pub shot_id: String,
    pub run_ref: Option<RunRef>,
    pub task_id: Option<String>,
    pub state: Option<String>,
    pub start_blocked: bool,
    pub result_revision: String,
    pub title: String,
    pub progress: RunProgress,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotRunStates {
    pub project_id: String,
    pub items: Vec<ShotRunState>,
    pub unlocated_active_count: usize,
}

#[async_trait::async_trait]
pub trait RunSummaryRepository: Send + Sync {
    /// Projects the same ordered, project-scoped snapshot. Returns at most
    /// limit + 1 matches for a page or a count + top three for activity.
    async fn read_summaries(
        &self,
        query: &RunSummaryQuery,
    ) -> Result<(Vec<RunSummary>, usize), RepositoryError>;

    async fn read_shot_states(
        &self,
        project_id: &str,
        shot_ids: &[String],
    ) -> Result<ShotRunStates, RepositoryError>;
}

impl RunSummary {
    fn order_key(&self) -> RunSummaryOrderKey {
        RunSummaryOrderKey {
            updated_at: self.updated_at.clone(),
            source_rank: super::workspace::rank(self.run_ref.source),
            id: self.run_ref.id.clone(),
        }
    }

    pub fn matches(&self, query: &RunSummaryQuery) -> bool {
        let label = match (self.status, self.start_disposition) {
            ("QUEUED", Some("ready")) => "待启动",
            ("QUEUED", _) => "排队中",
            ("RUNNING", _) => "运行中",
            ("PAUSED", _) => "已暂停",
            ("FAILED", _) => "失败",
            ("PARTIAL", _) => "部分完成",
            ("SUCCEEDED", _) => "已完成",
            ("CANCELLED", _) => "已取消",
            _ => "待核查",
        };
        query.filter.includes(self.status)
            && (query.keyword.is_empty()
                || format!(
                    "{} {} {}{}",
                    self.title,
                    label,
                    self.error_summary.unwrap_or_default(),
                    if self.integrity == "review" {
                        " 待核查"
                    } else {
                        ""
                    },
                )
                .to_lowercase()
                .contains(&query.keyword))
    }

    pub fn activity_priority(&self) -> u8 {
        match self.status {
            "RUNNING" => 0,
            "PAUSED" => 1,
            _ => 2,
        }
    }
}

impl ProductRunFacade {
    pub async fn page(
        &self,
        repository: &dyn RunSummaryRepository,
        request: RunPageRequest,
    ) -> Result<RunSummaryPage, ProductError> {
        let RunPageRequest {
            project_id,
            filter,
            keyword,
            cursor,
            limit,
        } = request;
        validate_project(&project_id)?;
        let keyword = keyword.unwrap_or_default().trim().to_lowercase();
        if keyword.chars().count() > 120 {
            return Err(ProductError::new(
                "INVALID_INPUT",
                "搜索词最多 120 个字符。",
                None,
            ));
        }
        let last = cursor
            .map(|encoded| {
                let error = || {
                    ProductError::new(
                        "INVALID_RUN_CURSOR",
                        "运行列表已变更，请回到第一页刷新。",
                        None,
                    )
                };
                if encoded.len() > 4096 {
                    return Err(error());
                }
                let cursor: PageCursor = serde_json::from_str(&encoded).map_err(|_| error())?;
                if cursor.coverage != RUN_PAGE_COVERAGE
                    || cursor.project_id != project_id
                    || cursor.filter != filter
                    || cursor.keyword != keyword
                    || cursor.last.source_rank > 2
                    || cursor.last.id.is_empty()
                    || cursor.last.id.len() > 180
                    || chrono::DateTime::parse_from_rfc3339(&cursor.last.updated_at).is_err()
                {
                    return Err(error());
                }
                Ok(cursor.last)
            })
            .transpose()?;
        let limit = limit.unwrap_or(30).clamp(1, 100) as usize;
        let query = RunSummaryQuery {
            project_id,
            filter,
            keyword,
            last,
            limit,
            activity: false,
        };
        let started_at = std::time::Instant::now();
        let (mut items, _) = repository
            .read_summaries(&query)
            .await
            .map_err(ProductError::internal)?;
        let next_cursor = if items.len() > limit {
            items.truncate(limit);
            let cursor = PageCursor {
                coverage: RUN_PAGE_COVERAGE.to_owned(),
                project_id: query.project_id,
                filter: query.filter,
                keyword: query.keyword,
                last: items.last().expect("non-empty page").order_key(),
            };
            Some(serde_json::to_string(&cursor).map_err(ProductError::internal)?)
        } else {
            None
        };
        tracing::debug!(
            returned_rows = items.len(),
            more_pages = next_cursor.is_some(),
            includes_input_snapshots = false,
            elapsed_ms = started_at.elapsed().as_millis() as u64,
            "read run list projection"
        );
        Ok(RunSummaryPage {
            items,
            next_cursor,
            coverage: RUN_PAGE_COVERAGE,
        })
    }

    pub async fn shot_run_states(
        &self,
        repository: &dyn RunSummaryRepository,
        request: ShotRunStateRequest,
    ) -> Result<ShotRunStates, ProductError> {
        validate_project(&request.project_id)?;
        let ids = request.shot_ids.iter().collect::<HashSet<_>>();
        if ids.len() != request.shot_ids.len()
            || ids.len() > 100
            || ids.iter().any(|id| id.is_empty() || id.len() > 180)
        {
            return Err(ProductError::new(
                "INVALID_INPUT",
                "分镜列表无效或超过 100 个。",
                None,
            ));
        }
        let report = repository
            .read_shot_states(&request.project_id, &request.shot_ids)
            .await
            .map_err(ProductError::internal)?;
        if report.items.len() != ids.len() {
            return Err(ProductError::new(
                "SHOT_RUN_SCOPE_MISMATCH",
                "有分镜已删除或不属于当前项目，请刷新。",
                None,
            ));
        }
        Ok(report)
    }

    pub async fn activity(
        &self,
        repository: &dyn RunSummaryRepository,
        project_id: String,
    ) -> Result<RunActivitySummary, ProductError> {
        validate_project(&project_id)?;
        let query = RunSummaryQuery {
            project_id,
            filter: RunListFilter::Active,
            activity: true,
            limit: 3,
            ..RunSummaryQuery::default()
        };
        let (items, total) = repository
            .read_summaries(&query)
            .await
            .map_err(ProductError::internal)?;
        let primary_task_id = items.first().and_then(|run| run.live_task_id.clone());
        Ok(RunActivitySummary {
            total,
            items,
            primary_task_id,
        })
    }
}

fn validate_project(project_id: &str) -> Result<(), ProductError> {
    crate::domain::validate_project_id(project_id)
        .map_err(|_| ProductError::new("INVALID_INPUT", "项目标识无效。", None))
}

pub(crate) fn batch_display_status(
    batch: &str,
    blocked: bool,
    first_stage: bool,
    progress: &RunProgress,
) -> Option<&'static str> {
    Some(match batch {
        "READY" if blocked => "PAUSED",
        "READY" => "QUEUED",
        "RUNNING" => "RUNNING",
        "PAUSED" => "PAUSED",
        "COMPLETED" if first_stage && progress.succeeded > 0 => "PAUSED",
        "COMPLETED" => terminal_status(progress),
        _ => return None,
    })
}

pub(crate) fn task_display_status(status: &str) -> Option<&'static str> {
    Some(match status {
        "SUCCEEDED" => "SUCCEEDED",
        "FAILED" => "FAILED",
        "CANCELLED" => "CANCELLED",
        "QUEUED" | "CREATED" => "QUEUED",
        "VALIDATING" | "PREPARING" | "RUNNING" | "COLLECTING" | "CANCEL_REQUESTED" => "RUNNING",
        _ => return None,
    })
}

pub(crate) fn production_display_status(
    status: &str,
    progress: &RunProgress,
) -> Option<&'static str> {
    Some(match status {
        "PARTIAL_FAILED" => "PARTIAL",
        "SUCCEEDED" => terminal_status(progress),
        "FAILED" => "FAILED",
        "CANCELLED" => "CANCELLED",
        "RUNNING" => "RUNNING",
        "WAITING_FOR_SELECTION" => "PAUSED",
        "DRAFT" | "READY" => "QUEUED",
        _ => return None,
    })
}

pub(crate) const UNCERTAIN: &str = "ComfyUI 可能已收到任务。请先核对原任务的队列或历史记录。";
pub(crate) const DISCONNECTED: &str = "与 ComfyUI 的连接已断开，批次已暂停。失败的镜头不会被「继续运行」覆盖，请先重试失败项，再启动运行。";
pub(crate) const FAILED_INPUT: &str = "部分生成未完成，请检查失败项与输入。";
