//! Registry identity and comparison reads; does not publish or activate packages.
use super::*;

impl WorkflowOnboardingService {
    pub(super) async fn existing_packages_for_identity(
        &self,
        workflow_sha256: &str,
        workflow: &WorkflowDocument,
    ) -> Result<Vec<ExistingWorkflowPackage>, WorkflowOnboardingError> {
        if self.registry_service.is_some() {
            return self
                .existing_packages_from_registry(workflow_sha256, workflow)
                .await;
        }

        let packages = self.source.load_packages().await.map_err(|error| {
            WorkflowOnboardingError::new("WORKFLOW_LIBRARY_ERROR", error.to_string())
        })?;
        let loaded = packages
            .into_iter()
            .filter_map(|package| match package {
                WorkflowPackageLoad::Loaded(files) => Some(files),
                WorkflowPackageLoad::Invalid { .. } => None,
            })
            .collect::<Vec<_>>();

        let parsed = loaded
            .into_iter()
            .filter_map(parse_existing_workflow_package)
            .collect::<Vec<_>>();
        let raw_matches = parsed
            .iter()
            .filter(|package| sha256(package.files.workflow_json.as_bytes()) == workflow_sha256)
            .map(|package| ExistingWorkflowPackage {
                manifest: package.manifest.clone(),
                files: package.files.clone(),
                recipe: package.recipe.clone(),
                match_type: ExistingWorkflowMatchType::RawSha,
                source_kind: None,
                library_state: None,
            })
            .collect::<Vec<_>>();
        if !raw_matches.is_empty() {
            return Ok(raw_matches);
        }

        let semantic_sha = semantic_workflow_sha256(workflow);
        let semantic_matches = parsed
            .iter()
            .filter_map(|package| {
                let existing_workflow =
                    parse_api_workflow_string(&package.files.workflow_json).ok()?;
                if semantic_workflow_sha256(&existing_workflow) != semantic_sha {
                    return None;
                }
                Some(ExistingWorkflowPackage {
                    manifest: package.manifest.clone(),
                    files: package.files.clone(),
                    recipe: package.recipe.clone(),
                    match_type: ExistingWorkflowMatchType::SemanticSha,
                    source_kind: None,
                    library_state: None,
                })
            })
            .collect::<Vec<_>>();
        if !semantic_matches.is_empty() {
            return Ok(semantic_matches);
        }

        Ok(parsed
            .into_iter()
            .filter_map(|package| {
                let existing_workflow =
                    parse_api_workflow_string(&package.files.workflow_json).ok()?;
                if structural_workflow_sha256(&existing_workflow)
                    != structural_workflow_sha256(workflow)
                {
                    return None;
                }
                Some(ExistingWorkflowPackage {
                    manifest: package.manifest,
                    files: package.files,
                    recipe: package.recipe,
                    match_type: ExistingWorkflowMatchType::StructuralSha,
                    source_kind: None,
                    library_state: None,
                })
            })
            .collect())
    }

    pub(super) async fn identity_package_files(
        &self,
    ) -> Result<Vec<WorkflowPackageFiles>, WorkflowOnboardingError> {
        if let Some(registry) = &self.registry_service {
            return Ok(registry
                .identity_candidates()
                .await
                .map_err(|error| {
                    WorkflowOnboardingError::new("WORKFLOW_REGISTRY_ERROR", error.to_string())
                })?
                .into_iter()
                .map(identity_candidate_files)
                .collect());
        }
        let packages = self.source.load_packages().await.map_err(|error| {
            WorkflowOnboardingError::new("WORKFLOW_LIBRARY_ERROR", error.to_string())
        })?;
        Ok(packages
            .into_iter()
            .filter_map(|package| match package {
                WorkflowPackageLoad::Loaded(files) => Some(files),
                WorkflowPackageLoad::Invalid { .. } => None,
            })
            .collect())
    }

    pub(super) async fn existing_packages_from_registry(
        &self,
        workflow_sha256: &str,
        workflow: &WorkflowDocument,
    ) -> Result<Vec<ExistingWorkflowPackage>, WorkflowOnboardingError> {
        let candidates = self
            .registry_service
            .as_ref()
            .expect("registry service is checked before registry identity lookup")
            .identity_candidates()
            .await
            .map_err(|error| {
                WorkflowOnboardingError::new("WORKFLOW_REGISTRY_ERROR", error.to_string())
            })?;

        let parsed = candidates
            .into_iter()
            .filter_map(|candidate| {
                let existing_workflow =
                    parse_api_workflow_string(&candidate.api_workflow_json).ok()?;
                let files = identity_candidate_files(candidate.clone());
                let recipe = RecipeParser::parse(&candidate.recipe_yaml).ok()?;
                let manifest = WorkflowManifest::parse(&files.manifest_yaml).ok()?;
                Some((candidate, existing_workflow, manifest, files, recipe))
            })
            .collect::<Vec<_>>();

        let raw_matches = parsed
            .iter()
            .filter(|(candidate, _, _, _, _)| candidate.workflow_sha256 == workflow_sha256)
            .map(
                |(candidate, _, manifest, files, recipe)| ExistingWorkflowPackage {
                    manifest: manifest.clone(),
                    files: files.clone(),
                    recipe: recipe.clone(),
                    match_type: ExistingWorkflowMatchType::RawSha,
                    source_kind: Some(candidate.source_kind.clone()),
                    library_state: Some(candidate.library_state.clone()),
                },
            )
            .collect::<Vec<_>>();
        if !raw_matches.is_empty() {
            return Ok(raw_matches);
        }

        let semantic_sha = semantic_workflow_sha256(workflow);
        let semantic_matches = parsed
            .iter()
            .filter(|(_, existing_workflow, _, _, _)| {
                semantic_workflow_sha256(existing_workflow) == semantic_sha
            })
            .map(
                |(candidate, _, manifest, files, recipe)| ExistingWorkflowPackage {
                    manifest: manifest.clone(),
                    files: files.clone(),
                    recipe: recipe.clone(),
                    match_type: ExistingWorkflowMatchType::SemanticSha,
                    source_kind: Some(candidate.source_kind.clone()),
                    library_state: Some(candidate.library_state.clone()),
                },
            )
            .collect::<Vec<_>>();
        if !semantic_matches.is_empty() {
            return Ok(semantic_matches);
        }

        Ok(parsed
            .into_iter()
            .filter_map(|(candidate, existing_workflow, manifest, files, recipe)| {
                (structural_workflow_sha256(&existing_workflow)
                    == structural_workflow_sha256(workflow))
                .then_some(ExistingWorkflowPackage {
                    manifest,
                    files,
                    recipe,
                    match_type: ExistingWorkflowMatchType::StructuralSha,
                    source_kind: Some(candidate.source_kind),
                    library_state: Some(candidate.library_state),
                })
            })
            .collect())
    }

    pub(super) async fn is_archived_package(
        &self,
        workflow_id: &str,
        workflow_version: &str,
    ) -> Result<bool, WorkflowOnboardingError> {
        if let Some(registry) = &self.registry_service {
            let workflow = registry.get(workflow_id).await.map_err(|error| {
                WorkflowOnboardingError::new("WORKFLOW_REGISTRY_ERROR", error.to_string())
            })?;
            return Ok(workflow.library_state == WORKFLOW_LIBRARY_REMOVED);
        }
        let (Some(runtime_repository), Some(state_repository)) =
            (&self.runtime_repository, &self.state_repository)
        else {
            return Ok(false);
        };
        let versions = runtime_repository
            .list_versions()
            .await
            .map_err(|error| WorkflowOnboardingError::new("DATABASE_ERROR", error.to_string()))?;
        let Some(version) = versions.into_iter().find(|version| {
            version.workflow_id == workflow_id && version.workflow_version == workflow_version
        }) else {
            return Ok(false);
        };
        Ok(state_repository
            .find_state(&version.workflow_version_id)
            .await
            .map_err(|error| WorkflowOnboardingError::new("DATABASE_ERROR", error.to_string()))?
            .is_some_and(|state| state.archived))
    }
}
