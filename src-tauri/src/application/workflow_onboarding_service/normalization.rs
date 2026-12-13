//! Converts authoring graph drafts through the existing graph normalizer and diagnostics.
use super::*;

impl WorkflowOnboardingService {
    pub(super) async fn normalize_pending_ui_draft(
        &self,
        draft_id: &str,
        initial: &WorkflowOnboardingDraft,
    ) -> Result<
        Option<(
            CapabilityCheckView,
            Vec<WorkflowNodeView>,
            WorkflowAnalysisReport,
        )>,
        WorkflowOnboardingError,
    > {
        let pending_with_issues = |diagnostics: Vec<WorkflowNormalizationDiagnosticView>,
                                   state: CapabilityState,
                                   issues: Vec<CapabilityIssueView>|
         -> Result<
            Option<(
                CapabilityCheckView,
                Vec<WorkflowNodeView>,
                WorkflowAnalysisReport,
            )>,
            WorkflowOnboardingError,
        > {
            let capability = CapabilityCheckView {
                state,
                checked_at: Some(self.clock.now().to_rfc3339()),
                issues,
                profile: None,
            };
            self.with_registry(|registry| {
                let draft = registry.get_mut(draft_id)?;
                draft.normalized_api = None;
                draft.workflow_sha256 = draft.raw_sha256.clone();
                draft.compatibility_context = None;
                draft.normalization_state = WorkflowNormalizationState::UiSourcePending;
                draft.normalization_diagnostics = diagnostics;
                draft.nodes.clear();
                draft.analysis = None;
                draft.capability = capability.clone();
                draft.recognition = draft
                    .recognition
                    .clone()
                    .with_runtime_capability(runtime_capability_summary(&capability));
                Ok(())
            })??;
            Ok(None)
        };
        let pending = |diagnostics: Vec<WorkflowNormalizationDiagnosticView>,
                       state: CapabilityState| {
            pending_with_issues(diagnostics, state, Vec::new())
        };

        let object = match self.comfy_adapter.get_object_info().await {
            Ok(object) if object.is_object() => object,
            Ok(_) => {
                return pending(
                    vec![WorkflowNormalizationDiagnosticView::basic(
                        "COMFY_PROTOCOL_ERROR",
                        "ComfyUI object_info response is not an object",
                    )],
                    CapabilityState::IncompatibleInputValues,
                );
            }
            Err(ComfyAdapterError::Offline(_) | ComfyAdapterError::Timeout(_)) => {
                return pending(
                    vec![WorkflowNormalizationDiagnosticView::basic(
                        "WAITING_FOR_COMFY_UI",
                        "等待 ComfyUI 连接后继续解析此 UI 工作流。",
                    )],
                    CapabilityState::ComfyOffline,
                );
            }
            Err(error) => {
                return pending(
                    vec![WorkflowNormalizationDiagnosticView::basic(
                        "COMFY_PROTOCOL_ERROR",
                        error.to_string(),
                    )],
                    CapabilityState::IncompatibleInputValues,
                );
            }
        };

        let mut feature_block: Option<WorkflowUiFeatureObservation> = None;
        let mut normalized_features: Option<Vec<WorkflowUiFeatureObservation>> = None;
        let lower = |error: &dyn std::fmt::Display| {
            PendingNormalizationError::from_lower_layer(error.to_string())
        };
        let result = (|| -> Result<_, PendingNormalizationError> {
            let schema = RecognitionSchemaContext::parse(&object);
            let source_value: Value =
                serde_json::from_slice(&initial.raw_bytes).map_err(|error| {
                    PendingNormalizationError::new(
                        PendingNormalizationCode::NormalizationBlocked,
                        format!("UI_JSON_INVALID: {error}"),
                    )
                })?;
            let schema_fingerprint = canonical_schema_fingerprint(&object);
            let fingerprint = HistoricalUiSerializationFingerprint::from_source_value(
                &source_value,
                schema_fingerprint.clone(),
                &schema,
            )
            .map_err(|error| lower(&error))?;
            // Missing node classes are the actionable root cause: the UI source
            // cannot be normalized without their schemas, so report them before
            // profile resolution folds them into a generic provenance mismatch.
            if !fingerprint.schema_lineage.missing_node_classes.is_empty() {
                let legacy_frontend_unknown = initial.frontend_version.is_none()
                    && fingerprint.positional_widget_cursor_gap
                    && !fingerprint.dynamic_input_evidence;
                return Err(PendingNormalizationError::missing_nodes(
                    fingerprint.schema_lineage.missing_node_classes.clone(),
                    legacy_frontend_unknown,
                ));
            }
            let workflow_format_version = initial
                .workflow_format_version
                .as_deref()
                .ok_or_else(|| {
                    PendingNormalizationError::new(
                        PendingNormalizationCode::WorkflowFormatVersionUnknown,
                        "WORKFLOW_FORMAT_VERSION_UNKNOWN: source UI workflow has no workflow format version provenance",
                    )
                })?;
            let resolved_profile =
                UiCompatibilityProfileResolver::resolve(UiCompatibilityResolutionInput {
                    workflow_format_version,
                    frontend_version: initial.frontend_version.as_deref(),
                    fingerprint: &fingerprint,
                    // Live ComfyUI `/object_info` was fetched directly from the active runtime
                    // and verified against every node class in this workflow.
                    schema_provenance: SchemaSnapshotProvenance::Paired,
                });
            let live_verified_current_version = !resolved_profile.execution_supported()
                && resolved_profile.primary_diagnostic()
                    == Some("frontend_provenance_insufficient")
                && workflow_format_version
                    == crate::application::workflow_ui_serialization::SUPPORTED_WORKFLOW_FORMAT_VERSION
                && resolved_profile.evidence.schema_lineage.status
                    == crate::application::workflow_ui_compatibility::SchemaLineageStatus::Compatible
                && resolved_profile.required_contracts.is_empty();
            if !resolved_profile.execution_supported() && !live_verified_current_version {
                let diagnostic = resolved_profile
                    .primary_diagnostic()
                    .unwrap_or("historical_serialization_fingerprint_unknown");
                let code = match diagnostic {
                    "frontend_provenance_insufficient" => {
                        PendingNormalizationCode::FrontendVersionUnknown
                    }
                    "historical_profile_detected_but_not_implemented" => {
                        PendingNormalizationCode::HistoricalProfileDetectedButNotImplemented
                    }
                    "object_info_schema_lineage_mismatch"
                    | "object_info_schema_provenance_mismatch"
                    | "schema_snapshot_provenance_insufficient" => {
                        PendingNormalizationCode::ObjectInfoSchemaProvenanceMismatch
                    }
                    "object_info_schema_lineage_drift" => {
                        PendingNormalizationCode::ObjectInfoSchemaLineageDrift
                    }
                    "serialization_evidence_partial" => {
                        PendingNormalizationCode::SerializationEvidencePartial
                    }
                    "provenance_fingerprint_conflict" => {
                        PendingNormalizationCode::ProvenanceFingerprintConflict
                    }
                    _ => PendingNormalizationCode::HistoricalSerializationFingerprintUnknown,
                };
                return Err(PendingNormalizationError::new(
                    code,
                    format!(
                        "{}: contracts=[{}] serialization_evidence={} schema_provenance={} ({})",
                        code.as_str(),
                        resolved_profile
                            .required_contracts
                            .iter()
                            .map(|contract| contract.as_str())
                            .collect::<Vec<_>>()
                            .join(","),
                        resolved_profile.serialization_evidence_status.as_str(),
                        resolved_profile.schema_provenance.as_str(),
                        diagnostic
                    ),
                ));
            }
            let normalization_contracts = if live_verified_current_version {
                BTreeSet::from([
                    crate::application::workflow_ui_serialization::FrontendSerializationContract::Current,
                ])
            } else {
                resolved_profile
                    .contracts_for_normalization()
                    .ok_or_else(|| {
                        PendingNormalizationError::new(
                            PendingNormalizationCode::NormalizationBlocked,
                            "SERIALIZATION_EVIDENCE_NOT_RESOLVED",
                        )
                    })?
            };
            let is_historical = resolved_profile.serialization_evidence_status
                == SerializationEvidenceStatus::ResolvedHistorical;
            let compatibility = if is_historical || live_verified_current_version {
                NormalizationCompatibilityContext::from_historical_source(
                    workflow_format_version,
                    resolved_profile.evidence.frontend_version.as_deref(),
                    schema_fingerprint,
                )
            } else {
                NormalizationCompatibilityContext::from_source(
                    workflow_format_version,
                    resolved_profile.evidence.frontend_version.as_deref(),
                    schema_fingerprint,
                )
                .map_err(|error| lower(&error))?
            };
            let profile = if live_verified_current_version {
                FrontendSerializationProfile::live_schema_verified_from_context(
                    &compatibility,
                    normalization_contracts,
                )
            } else {
                FrontendSerializationProfile::from_contracts_from_context(
                    &compatibility,
                    normalization_contracts,
                )
            }
            .map_err(|error| lower(&error))?;
            let descriptors =
                UiSerializationDescriptorSet::build(&schema, profile, compatibility.clone())
                    .map_err(|error| lower(&error))?;
            let ui_document = parse_ui_workflow_value_with_descriptors(&source_value, &descriptors)
                .map_err(|error| lower(&error))?;
            let feature_set = ui_document.features.with_schema(&ui_document, &descriptors);
            normalized_features = Some(feature_set.observations.clone());
            if let Some(observation) = feature_set.blocking_observation() {
                feature_block = Some(observation.clone());
                return Err(PendingNormalizationError::new(
                    PendingNormalizationCode::UnsupportedUiFeature,
                    format!("UNSUPPORTED_UI_FEATURE:{}", observation.feature.as_str()),
                ));
            }
            let normalized =
                normalize_ui_workflow(&ui_document, &descriptors).map_err(|error| lower(&error))?;
            let mut nodes =
                inspect_workflow(&normalized.workflow).map_err(|error| lower(&error))?;
            enrich_nodes_with_schema(&mut nodes, &schema);
            let output_roots = output_root_selections_from_mappings(&initial.output_mappings);
            let analysis = WorkflowAnalysisService::analyze_workflow_with_schema_and_output_roots(
                &normalized.workflow,
                &normalized.api_bytes,
                Some(&schema),
                &output_roots,
            );
            let capability = evaluate_capability_with_schema_and_analysis(
                &normalized.workflow,
                &nodes,
                &schema,
                &BTreeSet::new(),
                &analysis,
            );
            Ok((normalized, nodes, capability, analysis))
        })();

        match result {
            Ok((normalized, nodes, capability, analysis)) => {
                self.with_registry(|registry| {
                    let draft = registry.get_mut(draft_id)?;
                    draft.workflow_sha256 = sha256(&normalized.api_bytes);
                    draft.normalized_api = Some(normalized.workflow.clone());
                    draft.compatibility_context = Some(normalized.compatibility.clone());
                    draft.normalization_state = WorkflowNormalizationState::NormalizedApiReady;
                    draft.normalization_diagnostics.clear();
                    if let Some(features) = normalized_features.take() {
                        draft.ui_features = features;
                    }
                    draft.nodes = nodes.clone();
                    Ok(())
                })??;
                Ok(Some((capability, nodes, analysis)))
            }
            Err(error) => {
                if let Some(observation) = feature_block {
                    return pending(
                        vec![WorkflowNormalizationDiagnosticView::from_feature(
                            &observation,
                            initial.frontend_version.as_deref(),
                            initial.workflow_format_version.as_deref(),
                        )],
                        CapabilityState::IncompatibleInputValues,
                    );
                }
                if error.code == PendingNormalizationCode::MissingNodes
                    && error.missing_classes.is_empty()
                {
                    return pending(
                        vec![WorkflowNormalizationDiagnosticView::basic(
                            error.code.as_str(),
                            error.message,
                        )],
                        CapabilityState::MissingNodes,
                    );
                }
                if error.code == PendingNormalizationCode::MissingNodes {
                    let node_ids_by_class = ui_node_ids_by_class(&initial.raw_bytes);
                    let mut diagnostics = Vec::new();
                    let mut issues = Vec::new();
                    for class_type in &error.missing_classes {
                        let node_ids = node_ids_by_class
                            .get(class_type)
                            .cloned()
                            .unwrap_or_default();
                        let message = format!("缺少 ComfyUI 节点类型：{class_type}");
                        let mut diagnostic =
                            WorkflowNormalizationDiagnosticView::basic("MISSING_NODE", &message);
                        diagnostic.node_type = Some(class_type.clone());
                        diagnostic.node_id = node_ids.first().cloned();
                        diagnostics.push(diagnostic);
                        issues.push(CapabilityIssueView {
                            code: "MISSING_NODE".to_owned(),
                            class_type: Some(class_type.clone()),
                            node_id: None,
                            affected_node_ids: node_ids,
                            input_name: None,
                            current_value: None,
                            message: format!("Missing ComfyUI node class {class_type}"),
                        });
                    }
                    if error.legacy_frontend_unknown {
                        // Keep the pre-existing actionable provenance hint for
                        // UI sources without frontend provenance.
                        diagnostics.push(WorkflowNormalizationDiagnosticView::basic(
                            PendingNormalizationCode::FrontendVersionUnknown.as_str(),
                            error.message.clone(),
                        ));
                    }
                    return pending_with_issues(diagnostics, CapabilityState::MissingNodes, issues);
                }
                pending(
                    vec![WorkflowNormalizationDiagnosticView::basic(
                        error.code.as_str(),
                        error.message,
                    )],
                    CapabilityState::IncompatibleInputValues,
                )
            }
        }
    }
}
