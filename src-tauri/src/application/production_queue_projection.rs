//! Read-only recovery projection. No dispatch or persistence.
use super::*;

pub(super) fn batch_allows_retry(detail: &ProductionBatchDetail) -> bool {
    detail.batch.archived_at.is_none()
        && detail.batch.status != ProductionBatchStatus::Running
        && !detail.items.iter().any(|item| match item.status {
            ProductionBatchItemStatus::Dispatching | ProductionBatchItemStatus::Dispatched => true,
            ProductionBatchItemStatus::Pending => {
                detail.batch.status != ProductionBatchStatus::Paused
            }
            _ => false,
        })
}

pub(crate) fn build_partial_resume_plan(
    detail: &ProductionBatchDetail,
) -> Result<ProductionPartialResumePlan, String> {
    let lineages = build_retry_lineages(&detail.items)?;
    let items_by_id = detail
        .items
        .iter()
        .map(|item| (item.id.as_str(), item))
        .collect::<HashMap<_, _>>();
    let mut resolved = 0;
    let mut auto_resumable = 0;
    let mut review_required = 0;
    let mut pending = 0;
    let mut active = 0;
    let mut entries = Vec::with_capacity(lineages.len());

    for lineage in lineages {
        let root = items_by_id
            .get(lineage.root_item_id.as_str())
            .ok_or_else(|| retry_lineage_error("root item disappeared while building plan"))?;
        let leaf = items_by_id
            .get(lineage.leaf_item_id.as_str())
            .ok_or_else(|| retry_lineage_error("leaf item disappeared while building plan"))?;
        let (status, eligibility) = partial_resume_state(leaf);
        match status {
            PARTIAL_STATUS_RESOLVED => resolved += 1,
            PARTIAL_STATUS_AUTO_RESUMABLE => auto_resumable += 1,
            PARTIAL_STATUS_REVIEW_REQUIRED => review_required += 1,
            PARTIAL_STATUS_PENDING => pending += 1,
            PARTIAL_STATUS_ACTIVE => active += 1,
            _ => unreachable!("partial resume state is closed over"),
        }
        entries.push(ProductionPartialResumeEntry {
            root_item_id: lineage.root_item_id,
            leaf_item_id: lineage.leaf_item_id,
            ordinal: root.ordinal,
            attempt_count: lineage.attempt_count,
            status: status.to_owned(),
            task_id: leaf.task_id.clone(),
            error_code: leaf.error_code.clone(),
            error_message: leaf.error_message.clone(),
            eligibility: eligibility.to_owned(),
        });
    }

    Ok(ProductionPartialResumePlan {
        batch_id: detail.batch.id.as_str().to_owned(),
        logical_total: entries.len(),
        attempt_total: detail.items.len(),
        resolved,
        auto_resumable,
        review_required,
        pending,
        active,
        can_resume: batch_allows_retry(detail)
            && entries.len() <= MAX_PRODUCTION_BATCH_ITEMS
            && auto_resumable > 0,
        entries,
    })
}

fn partial_resume_state(item: &ProductionBatchItem) -> (&'static str, &'static str) {
    match item.status {
        ProductionBatchItemStatus::Succeeded => (PARTIAL_STATUS_RESOLVED, PARTIAL_ELIGIBILITY_NONE),
        ProductionBatchItemStatus::Pending => (PARTIAL_STATUS_PENDING, PARTIAL_ELIGIBILITY_BLOCKED),
        ProductionBatchItemStatus::Dispatching | ProductionBatchItemStatus::Dispatched => {
            (PARTIAL_STATUS_ACTIVE, PARTIAL_ELIGIBILITY_BLOCKED)
        }
        ProductionBatchItemStatus::Failed
        | ProductionBatchItemStatus::Cancelled
        | ProductionBatchItemStatus::Skipped
            if is_safe_requeue_source(item) =>
        {
            (
                PARTIAL_STATUS_AUTO_RESUMABLE,
                PARTIAL_ELIGIBILITY_AUTO_RESUMABLE,
            )
        }
        ProductionBatchItemStatus::Failed
        | ProductionBatchItemStatus::Cancelled
        | ProductionBatchItemStatus::Skipped => (
            PARTIAL_STATUS_REVIEW_REQUIRED,
            PARTIAL_ELIGIBILITY_REVIEW_REQUIRED,
        ),
    }
}
