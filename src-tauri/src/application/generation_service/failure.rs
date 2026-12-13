//! Failure classification and persisted diagnostic translation.
use super::*;

pub(super) fn history_error(history: &ComfyHistory) -> TaskError {
    let interrupted = matches!(
        classify_history_status(&history.status),
        HistoryResolution::Interrupted
    );
    TaskError {
        code: if interrupted {
            "EXECUTION_INTERRUPTED".to_owned()
        } else {
            execution_error_code(
                &history
                    .status
                    .messages
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_default(),
            )
            .to_owned()
        },
        message: history
            .status
            .messages
            .as_ref()
            .map(|messages| format!("ComfyUI history reported: {messages}"))
            .unwrap_or_else(|| {
                if interrupted {
                    "ComfyUI history reported an interrupted execution".to_owned()
                } else {
                    "ComfyUI history reported an execution error".to_owned()
                }
            }),
        raw: history.status.messages.clone(),
    }
}

pub(super) fn task_error_from_adapter(error: &ComfyAdapterError) -> TaskError {
    let (code, message, raw) = match error {
        ComfyAdapterError::Offline(message) => ("COMFY_OFFLINE", message.clone(), None),
        ComfyAdapterError::Timeout(message) => ("COMFY_TIMEOUT", message.clone(), None),
        ComfyAdapterError::Incompatible(message) | ComfyAdapterError::Protocol(message) => {
            ("COMFY_PROTOCOL_ERROR", message.clone(), None)
        }
        ComfyAdapterError::WorkflowValidation {
            message,
            node_errors,
        } => (
            "WORKFLOW_VALIDATION_FAILED",
            message.clone(),
            Some(node_errors.clone()),
        ),
        ComfyAdapterError::StreamDisconnected(message) => {
            ("COMFY_STREAM_DISCONNECTED", message.clone(), None)
        }
        ComfyAdapterError::HistoryNotFound(message) => ("HISTORY_NOT_FOUND", message.clone(), None),
        ComfyAdapterError::OutputDownload(message) => {
            ("OUTPUT_DOWNLOAD_FAILED", message.clone(), None)
        }
        ComfyAdapterError::OutputTooLarge(message) => ("OUTPUT_TOO_LARGE", message.clone(), None),
        ComfyAdapterError::ImageUpload(message) => {
            ("COMFY_IMAGE_UPLOAD_FAILED", message.clone(), None)
        }
        ComfyAdapterError::InputUpload(message) => {
            ("COMFY_INPUT_UPLOAD_FAILED", message.clone(), None)
        }
        ComfyAdapterError::InputUploadTooLarge(message) => {
            ("COMFY_INPUT_UPLOAD_TOO_LARGE", message.clone(), None)
        }
    };
    TaskError {
        code: code.to_owned(),
        message,
        raw,
    }
}

pub(crate) const SUBMISSION_OUTCOME_UNKNOWN: &str = "SUBMISSION_STATE_UNCERTAIN";

#[derive(Clone, Copy, PartialEq, Eq)]
enum SubmissionFailureDisposition {
    RejectedByEngine,
    OutcomeUnknown,
}

impl From<&ComfyAdapterError> for SubmissionFailureDisposition {
    fn from(error: &ComfyAdapterError) -> Self {
        match error {
            ComfyAdapterError::WorkflowValidation { .. } => Self::RejectedByEngine,
            _ => Self::OutcomeUnknown,
        }
    }
}

pub(super) fn task_error_from_submission_failure(
    error: &ComfyAdapterError,
    prompt_id: &str,
    client_id: &str,
    generation_execution_id: &str,
) -> TaskError {
    if SubmissionFailureDisposition::from(error) == SubmissionFailureDisposition::RejectedByEngine {
        return task_error_from_adapter(error);
    }
    TaskError {
        code: SUBMISSION_OUTCOME_UNKNOWN.to_owned(),
        message: format!(
            "POST /prompt submission outcome is unknown for execution {generation_execution_id}: {error}"
        ),
        raw: Some(serde_json::json!({
            "submissionState": SUBMISSION_OUTCOME_UNKNOWN,
            "promptId": prompt_id,
            "clientId": client_id,
            "generationExecutionId": generation_execution_id,
            "adapterError": task_error_from_adapter(error).raw,
        })),
    }
}

pub(super) fn task_error_from_output(error: &GenerationServiceError) -> TaskError {
    let (code, message) = match error {
        GenerationServiceError::OutputCollection(error) => (error.code(), error.to_string()),
        GenerationServiceError::AssetImport(error) => (error.code(), error.to_string()),
        _ => ("OUTPUT_IMPORT_FAILED", error.to_string()),
    };
    TaskError {
        code: code.to_owned(),
        message,
        raw: None,
    }
}

pub(super) fn task_error_from_input_prepare(error: &GenerationInputPrepareError) -> TaskError {
    TaskError {
        code: error.code().to_owned(),
        message: error.to_string(),
        raw: match error {
            GenerationInputPrepareError::ReferenceMappingIncomplete {
                input_key,
                expected_asset_ids,
                actual_asset_ids,
            } => Some(serde_json::json!({
                "inputKey": input_key,
                "expectedAssetIds": expected_asset_ids,
                "actualAssetIds": actual_asset_ids,
            })),
            GenerationInputPrepareError::DuplicateFirstLastAsset { asset_id } => {
                Some(serde_json::json!({
                    "phase": "input_validation",
                    "inputKeys": ["first_frame", "last_frame"],
                    "assetId": asset_id,
                }))
            }
            GenerationInputPrepareError::Upload {
                input_key,
                asset_id,
                error,
            } => Some(serde_json::json!({
                "phase": "upload",
                "inputKey": input_key,
                "assetId": asset_id,
                "errorKind": error.kind(),
            })),
            _ => None,
        },
    }
}
