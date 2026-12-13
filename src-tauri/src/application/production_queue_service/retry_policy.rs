//! Policy for retrying an existing queue item, not an execution entry point.
use super::*;

pub(super) fn is_transient_queue_failure(code: Option<&str>, message: Option<&str>) -> bool {
    if matches!(
        code,
        Some(
            crate::application::generation_service::SUBMISSION_OUTCOME_UNKNOWN
                | "QUEUE_DISPATCH_UNCERTAIN"
                | "COMFY_STREAM_DISCONNECTED"
        )
    ) {
        return false;
    }
    if let Some(code) = code {
        if matches!(
            code,
            "COMFY_OFFLINE" | "COMFY_TIMEOUT" | "COMFY_EXECUTION_TIMEOUT" | "COMFY_OOM"
        ) {
            return true;
        }
    }
    if code.is_some_and(|code| code != "EXECUTION_ERROR") {
        return false;
    }
    if let Some(message) = message {
        let lower = message.to_ascii_lowercase();
        if lower.contains("out of memory")
            || lower.contains("cuda error")
            || lower
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word == "oom")
            || lower.contains("timed out")
            || lower.contains("timeout")
            || lower.contains("connection reset")
            || lower.contains("broken pipe")
        {
            return true;
        }
    }
    false
}

pub(super) fn retry_chain_depth(items: &[ProductionBatchItem], item_id: &str) -> usize {
    let mut depth = 0usize;
    let mut current = item_id;
    let mut visited = HashSet::new();
    while visited.insert(current) {
        let Some(item) = items
            .iter()
            .find(|candidate| candidate.id.as_str() == current)
        else {
            break;
        };
        let Some(parent) = item.retry_of_item_id.as_deref() else {
            break;
        };
        depth += 1;
        current = parent;
    }
    depth
}
