//! Exact raw API reuse is a read path, not another publication or project binding.
use super::*;
use crate::application::{
    ports::RuntimeWorkflowVersionRecord,
    workflow_recognition_service::{
        RecipeFreshness, RecognitionConfidence, WorkflowIdentity, WorkflowRecognitionFormat,
    },
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowReuseCandidateView {
    pub workflow_id: String,
    pub workflow_version_id: String,
    pub recipe_id: String,
    pub name: String,
    pub workflow_version: String,
    pub recipe_version: String,
    pub category: String,
    pub mode: String,
    // Snapshot for stale selection detection. Never trust a client-supplied digest.
    #[serde(skip)]
    recipe_sha256: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowReuseResultView {
    pub candidate: WorkflowReuseCandidateView,
    pub capability: CapabilityCheckView,
    /// Admission to the video production catalog, not a guarantee of render success.
    pub runnable: bool,
}

fn stale() -> WorkflowOnboardingError {
    WorkflowOnboardingError::new(
        "WORKFLOW_REUSE_STALE",
        "所选工作流或配方已变更、停用或不可用，请重新选择原文件。",
    )
}

fn registry_error(error: impl fmt::Display) -> WorkflowOnboardingError {
    WorkflowOnboardingError::new("WORKFLOW_REGISTRY_ERROR", error.to_string())
}

impl WorkflowReuseCandidateView {
    async fn available(
        &self,
        registry: &WorkflowRegistryService,
    ) -> Result<bool, WorkflowOnboardingError> {
        let inspection = if self.category == "video" {
            registry
                .inspect_new_generation_availability(&self.workflow_version_id, &self.recipe_id)
                .await
        } else {
            registry
                .inspect_availability(&self.workflow_version_id, &self.recipe_id)
                .await
        };
        Ok(inspection.map_err(registry_error)?.available)
    }
}

impl WorkflowOnboardingService {
    pub(super) async fn exact_reuse_candidates(
        &self,
        raw_sha256: &str,
        graph: &WorkflowDocument,
    ) -> Result<Vec<WorkflowReuseCandidateView>, WorkflowOnboardingError> {
        let (Some(repository), Some(registry)) = (&self.runtime_repository, &self.registry_service)
        else {
            // Unregistered package directories and legacy-only fixtures are not authoritative.
            return Ok(Vec::new());
        };
        let mut candidates = Vec::new();
        let versions = repository
            .list_versions_for_sha(raw_sha256)
            .await
            .map_err(registry_error)?;
        for version in versions {
            if !matches_snapshot(&version, raw_sha256, graph) {
                continue;
            }
            for record in &version.recipes {
                if sha256(record.recipe_yaml.as_bytes()) != record.recipe_sha256 {
                    continue;
                }
                let Ok(recipe) = RecipeParser::parse(&record.recipe_yaml) else {
                    continue;
                };
                if recipe.outputs.is_empty()
                    || RecipeValidator::validate(&recipe).is_err()
                    || BindingValidator::validate(&recipe, graph).is_err()
                {
                    continue;
                }
                // Older API imports could save an image default even for a video graph.
                // Do not let a label override its confirmed outputs or the product policy.
                let category = if recipe
                    .outputs
                    .iter()
                    .all(|o| o.output_type == OutputType::Video)
                {
                    "video"
                } else if recipe
                    .outputs
                    .iter()
                    .all(|o| o.output_type == OutputType::Image)
                {
                    "image"
                } else {
                    continue;
                };
                let candidate = WorkflowReuseCandidateView {
                    workflow_id: version.workflow_id.clone(),
                    workflow_version_id: version.workflow_version_id.clone(),
                    recipe_id: record.recipe_id.clone(),
                    name: version.name.clone(),
                    workflow_version: version.workflow_version.clone(),
                    recipe_version: record.version.clone(),
                    category: category.to_owned(),
                    mode: version.mode.clone(),
                    recipe_sha256: record.recipe_sha256.clone(),
                };
                if candidate.available(registry).await? {
                    candidates.push(candidate);
                }
            }
        }
        Ok(candidates)
    }

    /// The caller must pass one of the pairs actually offered for this draft. Reusing the
    /// registered Recipe (not rebuilding it from editor fields) preserves clear_targets, etc.
    pub async fn reuse_import(
        &self,
        draft_id: &str,
        workflow_version_id: &str,
        recipe_id: &str,
    ) -> Result<WorkflowReuseResultView, WorkflowOnboardingError> {
        let draft = self.with_registry(|registry| registry.get(draft_id))??;
        let candidate = draft
            .reuse_candidates
            .iter()
            .find(|c| c.workflow_version_id == workflow_version_id && c.recipe_id == recipe_id)
            .cloned()
            .ok_or_else(stale)?;
        let registry = self.registry_service.as_ref().ok_or_else(stale)?;
        let repository = self.runtime_repository.as_ref().ok_or_else(stale)?;
        let graph = draft.normalized_workflow()?;
        let read_recipe = || async {
            let version = repository
                .find_version(workflow_version_id)
                .await
                .map_err(registry_error)?
                .ok_or_else(stale)?;
            if !matches_snapshot(&version, &draft.raw_sha256, graph)
                || version.workflow_id != candidate.workflow_id
                || version.workflow_version != candidate.workflow_version
                || !candidate.available(registry).await?
            {
                return Err(stale());
            }
            version
                .recipes
                .into_iter()
                .find(|r| {
                    r.recipe_id == recipe_id
                        && r.version == candidate.recipe_version
                        && r.recipe_sha256 == candidate.recipe_sha256
                        && sha256(r.recipe_yaml.as_bytes()) == candidate.recipe_sha256
                })
                .ok_or_else(stale)
        };
        let record = read_recipe().await?;
        let recipe = RecipeParser::parse(&record.recipe_yaml).map_err(|_| stale())?;
        let (capability, _) = self
            .check_capability_for_workflow_with_dynamic_targets_and_roots(
                &draft,
                &dynamic_binding_targets(&recipe),
                &output_root_selections_from_recipe(&recipe),
                true,
            )
            .await;
        // Never hold the lifecycle gate across a ComfyUI request. Reject a late result
        // if the runtime, the selected pair or the user's pending draft changed meanwhile.
        let _guard = registry.acquire_binding_mutation_guard().await;
        read_recipe().await?;
        self.with_registry(|drafts| {
            if !drafts.get(draft_id)?.reuse_candidates.contains(&candidate) {
                return Err(stale());
            }
            Ok(())
        })??;
        Ok(WorkflowReuseResultView {
            runnable: candidate.category == "video" && capability.state == CapabilityState::Ready,
            candidate,
            capability,
        })
    }
}

fn matches_snapshot(
    version: &RuntimeWorkflowVersionRecord,
    sha: &str,
    graph: &WorkflowDocument,
) -> bool {
    // The generator catalog only exposes active current versions.
    version.is_current
        && !version.library_removed
        && version.workflow_sha256 == sha
        && serde_json::from_str::<Value>(&version.api_workflow_json)
            .is_ok_and(|value| &value == graph.value())
}

// Selecting an exact API hash only proves identity. No mapping inference, runtime
// readiness or implicit choice among several recipes belongs in this preview.
pub(super) fn exact_preview(
    raw_sha256: String,
    nodes: &[WorkflowNodeView],
) -> WorkflowRecognitionReport {
    WorkflowRecognitionReport {
        format: WorkflowRecognitionFormat::Api,
        recognized: true,
        importable: true,
        executable: false,
        identity: WorkflowIdentity::ExactRaw,
        raw_sha256,
        semantic_sha256: None,
        structural_sha256: None,
        existing_workflow_id: None,
        existing_workflow_version: None,
        existing_name: None,
        category: "unknown".into(),
        mode: "unknown".into(),
        confidence: RecognitionConfidence::High,
        inputs: Vec::new(),
        outputs: Vec::new(),
        recipe_status: RecipeFreshness::Current,
        runtime_capability: RuntimeCapabilityState::NotChecked,
        capability_issues: Vec::new(),
        issues: Vec::new(),
        suggested_action: "REUSE_EXISTING".to_owned(),
        node_count: nodes.len(),
        unique_class_count: nodes
            .iter()
            .map(|n| &n.class_type)
            .collect::<HashSet<_>>()
            .len(),
    }
}
