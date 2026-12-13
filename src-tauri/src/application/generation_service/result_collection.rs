//! Collect and persist generation outputs without changing the execution owner.
use super::*;

impl GenerationService {
    pub(super) async fn complete_success(
        &self,
        task: &mut Task,
        recipe: &crate::domain::Recipe,
        project_id: &str,
        prompt_id: &str,
        history: Option<&ComfyHistory>,
        provenance_context: &GenerationProvenanceContext,
    ) -> Result<Task, GenerationServiceError> {
        if task.status == TaskStatus::CancelRequested {
            let event = task.record_cancel_not_effective(self.clock.now())?;
            self.task_repository
                .persist_runtime_update(task, &event)
                .await?;
            self.task_update_sink.publish(task);
        }
        if task.status != TaskStatus::Collecting {
            if let Err(error) = self
                .transition_and_persist(task, TaskStatus::Collecting)
                .await
            {
                match error {
                    GenerationServiceError::Repository(repo_error) => {
                        self.reload_if_cancel_requested(task, repo_error).await?;
                        let event = task.record_cancel_not_effective(self.clock.now())?;
                        self.task_repository
                            .persist_runtime_update(task, &event)
                            .await?;
                        self.task_update_sink.publish(task);
                        self.transition_and_persist(task, TaskStatus::Collecting)
                            .await?;
                    }
                    other => return Err(other),
                }
            }
        }

        let existing_mappings = self
            .asset_repository
            .list_output_mappings(&task.id)
            .await
            .map_err(GenerationServiceError::Repository)?;
        let existing_outputs: HashSet<(String, usize)> = existing_mappings
            .iter()
            .map(|mapping| (mapping.output_id.clone(), mapping.ordinal as usize))
            .collect();
        let fetched_history;
        let history = match history {
            Some(history) => history,
            None => {
                fetched_history = match self.comfy_adapter.get_history(prompt_id).await {
                    Ok(history) if history.prompt_id == prompt_id => history,
                    Ok(_) => return Err(self.fail_and_preserve(task, TaskError {
                        code: "OUTPUT_DOWNLOAD_FAILED".to_owned(), message: "history prompt identity mismatch".to_owned(), raw: None,
                    }, GenerationServiceError::OutputCollection(crate::application::output_collector::OutputCollectorError::Protocol { message: "history prompt identity mismatch".to_owned() })).await),
                    Err(error) => {
                        let original = GenerationServiceError::OutputCollection(crate::application::output_collector::map_adapter_error(error));
                        return Err(self.fail_and_preserve(task, task_error_from_output(&original), original).await);
                    }
                };
                &fetched_history
            }
        };
        let outputs = self
            .output_collector
            .collect_outputs_from_history_excluding(recipe, history, &existing_outputs)
            .await;
        let outputs = match outputs {
            Ok(outputs) => outputs,
            Err(error) => {
                let original = GenerationServiceError::OutputCollection(error);
                return Err(self
                    .fail_and_preserve(task, task_error_from_output(&original), original)
                    .await);
            }
        };
        if !outputs.is_empty() {
            if let Err(error) = self
                .asset_import_service
                .import_outputs(project_id, &task.id, outputs)
                .await
            {
                let original = GenerationServiceError::AssetImport(error);
                return Err(self
                    .fail_and_preserve(task, task_error_from_output(&original), original)
                    .await);
            }
        }
        let output_keys = self
            .asset_repository
            .list_output_mappings(&task.id)
            .await
            .map_err(GenerationServiceError::Repository)?
            .into_iter()
            .map(|mapping| (mapping.output_id, mapping.ordinal))
            .collect::<Vec<_>>();

        if let Some(service) = &self.provenance_lineage_service {
            if let Err(error) = service
                .capture_successful_generation(
                    project_id,
                    task.id.as_str(),
                    provenance_context,
                    &output_keys,
                )
                .await
            {
                let original = GenerationServiceError::ProvenanceCapture(error);
                return Err(self
                    .fail_and_preserve(
                        task,
                        TaskError {
                            code: "PROVENANCE_CAPTURE_FAILED".to_owned(),
                            message: original.to_string(),
                            raw: None,
                        },
                        original,
                    )
                    .await);
            }
        }

        self.persist_telemetry(
            task,
            TaskTelemetryPatch {
                collection_finished_at: Some(self.clock.now()),
                ..TaskTelemetryPatch::default()
            },
        )
        .await?;

        let previous_status = task.status;
        let mut event = task.succeed(self.clock.now())?;
        let warnings = history.status.parse_warnings();
        if !warnings.is_empty() {
            let payload = event.payload.get_or_insert_with(|| serde_json::json!({}));
            payload["parseWarnings"] = serde_json::json!(warnings);
        }
        if let Err(error) = self
            .task_repository
            .persist_transition(task, &event, previous_status)
            .await
        {
            tracing::error!(
                task_id = %task.id,
                error_type = std::any::type_name_of_val(&error),
                "assets imported but SUCCEEDED task persistence failed"
            );
            return Err(error.into());
        }
        self.task_update_sink.publish(task);
        Ok(task.clone())
    }
}
