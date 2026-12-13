use super::map_sqlx_error;
use crate::application::{
    ports::RepositoryError,
    product::run_facade::{
        batch_display_status, is_input_error, production_display_status, task_display_status,
        RunListFilter, RunProgress, RunRef, RunSource, RunSummary, RunSummaryQuery,
        RunSummaryRepository, ShotRunState, ShotRunStates, DISCONNECTED, FAILED_INPUT, UNCERTAIN,
    },
};
use futures_util::TryStreamExt;
use sqlx::{FromRow, SqlitePool};

pub struct SqliteRunSummaryRepository {
    pool: SqlitePool,
}

impl SqliteRunSummaryRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
struct SummaryRow {
    source_rank: u8,
    id: String,
    title: String,
    raw_status: String,
    updated_at: String,
    batch_status: Option<String>,
    batch_stage: Option<u8>,
    deferred_state: Option<String>,
    error_code: Option<String>,
    total: u32,
    succeeded: u32,
    failed: u32,
    cancelled: u32,
    result_count: u32,
    uncertain: bool,
    disconnected: bool,
    integrity_review: bool,
    live_task_id: Option<String>,
    ready_for_user: bool,
}

impl SummaryRow {
    fn project(self, project_id: &str) -> RunSummary {
        let progress = RunProgress {
            total: self.total as usize,
            succeeded: self.succeeded as usize,
            failed: self.failed as usize,
            cancelled: self.cancelled as usize,
        };
        let blocked = self.deferred_state.as_deref() == Some("BLOCKED");
        let (source, status) = match self.source_rank {
            0 => (
                RunSource::ProductionRun,
                if let Some(batch) = &self.batch_status {
                    batch_display_status(batch, blocked, self.batch_stage == Some(0), &progress)
                } else {
                    production_display_status(&self.raw_status, &progress)
                },
            ),
            1 => (
                RunSource::QueueBatch,
                batch_display_status(&self.raw_status, blocked, false, &progress),
            ),
            _ => (RunSource::Task, task_display_status(&self.raw_status)),
        };
        let unknown = status.is_none();
        let integrity_review = self.integrity_review || unknown || self.uncertain;
        let status = if !self.integrity_review {
            status.unwrap_or("PAUSED")
        } else {
            "PAUSED"
        };
        let start_disposition = if unknown || self.integrity_review {
            None
        } else if blocked {
            Some("blocked")
        } else if self.deferred_state.as_deref() == Some("WAITING") {
            Some("waiting")
        } else if status == "QUEUED" && self.ready_for_user {
            Some("ready")
        } else {
            None
        };
        let error_summary = if self.uncertain {
            Some(UNCERTAIN)
        } else if self.integrity_review || unknown {
            Some("运行关联或状态需要核查，请打开详情。")
        } else if self.disconnected && status == "PAUSED" {
            Some(DISCONNECTED)
        } else if blocked {
            Some("批次暂时无法启动，请查看运行详情。")
        } else if progress.failed > 0 || self.error_code.as_deref().is_some_and(is_input_error) {
            Some(FAILED_INPUT)
        } else {
            None
        };
        RunSummary {
            run_ref: RunRef {
                source,
                id: self.id,
            },
            project_id: project_id.to_owned(),
            title: self.title,
            status,
            start_disposition,
            updated_at: self.updated_at,
            progress,
            result_count: self.result_count as usize,
            error_summary,
            integrity: if integrity_review { "review" } else { "ok" },
            live_task_id: self
                .live_task_id
                .filter(|_| !self.integrity_review && !unknown),
        }
    }
}

#[derive(FromRow)]
struct ShotStateRow {
    shot_id: String,
    batch_id: Option<String>,
    task_id: Option<String>,
    state: Option<String>,
    start_blocked: bool,
    result_revision: String,
    unlocated_active_count: u32,
    title: String,
    progress_total: u32,
    progress_succeeded: u32,
    progress_failed: u32,
    progress_cancelled: u32,
}

#[async_trait::async_trait]
impl RunSummaryRepository for SqliteRunSummaryRepository {
    async fn read_summaries(
        &self,
        query: &RunSummaryQuery,
    ) -> Result<(Vec<RunSummary>, usize), RepositoryError> {
        // Candidate scope is independent of page vs count/priority. Only the
        // unfiltered history can cap exact root keys before projection.
        let root_selection = match query.filter {
            RunListFilter::Active => 1,
            RunListFilter::All if query.keyword.is_empty() => query.limit as i64 + 1,
            _ => 0,
        };
        let mut rows = sqlx::query_as::<_, SummaryRow>(include_str!("run_summary_facts.sql"))
            .bind(&query.project_id)
            .bind(root_selection)
            .bind(query.last.as_ref().map(|key| key.updated_at.as_str()))
            .bind(query.last.as_ref().map(|key| key.source_rank))
            .bind(query.last.as_ref().map(|key| key.id.as_str()))
            .fetch(&self.pool);
        let mut matches = Vec::with_capacity(query.limit + 1);
        let mut total = 0;
        while let Some(row) = rows.try_next().await.map_err(map_sqlx_error)? {
            let summary = row.project(&query.project_id);
            if !summary.matches(query) {
                continue;
            }
            total += 1;
            if query.activity {
                // Stable on equal priority: SQL already ordered by date/rank/id.
                let index = matches.partition_point(|run: &RunSummary| {
                    run.activity_priority() <= summary.activity_priority()
                });
                if index < query.limit {
                    matches.insert(index, summary);
                    matches.truncate(query.limit);
                }
            } else {
                matches.push(summary);
                if matches.len() > query.limit {
                    break;
                }
            }
        }
        Ok((matches, total))
    }

    async fn read_shot_states(
        &self,
        project_id: &str,
        shot_ids: &[String],
    ) -> Result<ShotRunStates, RepositoryError> {
        let encoded = serde_json::to_string(shot_ids).map_err(|error| {
            RepositoryError::serialization("shot run states", error.to_string())
        })?;
        let rows = sqlx::query_as::<_, ShotStateRow>(include_str!("run_shot_facts.sql"))
            .bind(project_id)
            .bind(encoded)
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_error)?;
        let unlocated_active_count = rows
            .first()
            .map_or(0, |row| row.unlocated_active_count as usize);
        let items = rows
            .into_iter()
            .map(|row| {
                let state = row.state.map(|state| {
                    match state.as_str() {
                        "PAUSED" => "PAUSED",
                        "CREATED" | "VALIDATING" | "PREPARING" | "QUEUED" => "QUEUED",
                        _ => task_display_status(&state).unwrap_or("UNKNOWN"),
                    }
                    .to_owned()
                });
                let run_ref = if state.as_deref() == Some("UNKNOWN") {
                    None
                } else if let Some(id) = row.batch_id {
                    Some(RunRef {
                        source: RunSource::QueueBatch,
                        id,
                    })
                } else {
                    row.task_id.clone().map(|id| RunRef {
                        source: RunSource::Task,
                        id,
                    })
                };
                ShotRunState {
                    shot_id: row.shot_id,
                    run_ref,
                    task_id: row.task_id,
                    state,
                    start_blocked: row.start_blocked,
                    result_revision: row.result_revision,
                    title: row.title,
                    progress: RunProgress {
                        total: row.progress_total as usize,
                        succeeded: row.progress_succeeded as usize,
                        failed: row.progress_failed as usize,
                        cancelled: row.progress_cancelled as usize,
                    },
                }
            })
            .collect();
        Ok(ShotRunStates {
            project_id: project_id.to_owned(),
            items,
            unlocated_active_count,
        })
    }
}
