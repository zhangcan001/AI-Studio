import { invokeCommand as invoke } from "../ipc";
import { buildAssetMediaUrl } from "../mediaUrl";
import type {
  AssetRelationView,
  AssetVersionView,
  AssetView,
} from "../../types/asset";
import type { AssetVideoPromptView } from "../../types/assetVideoPrompt";
import type { AssetTag, ProjectTemplate, TemplateProjectResult } from "../../types/organization";
import type {
  ProductionAuditActivity,
  ProductionAuditIntegrity,
  ProductionAuditLineage,
  ProductionAuditLineageRequest,
  ProductionAuditSnapshotDetail,
  ProductionAuditSnapshotDetailRequest,
  ProductionAuditSummary,
} from "../../types/productionAudit";
import type { GenerationAssetVersionView, GenerationToolUsageView } from "../../types/provenance";

export function readAssetImage(projectId: string, assetId: string): Promise<ArrayBuffer> {
  return invoke<ArrayBuffer>("asset_read_image", { projectId, assetId });
}

export function readAssetThumbnail(projectId: string, assetId: string): Promise<ArrayBuffer> {
  return invoke<ArrayBuffer>("asset_read_thumbnail", { projectId, assetId });
}

export function getAssetMediaUrl(
  projectId: string,
  assetId: string,
  mediaKind: "video" | "audio" = "video",
): string {
  return buildAssetMediaUrl(projectId, assetId, mediaKind);
}

export function getAsset(projectId: string, assetId: string): Promise<AssetView> {
  return invoke<AssetView>("asset_get", { projectId, assetId });
}

export function getAssetVideoPrompt(projectId: string, assetId: string): Promise<AssetVideoPromptView | null> {
  return invoke<AssetVideoPromptView | null>("asset_video_prompt_get", { projectId, assetId });
}

export function setAssetVideoPrompt(
  projectId: string,
  assetId: string,
  promptText: string,
): Promise<AssetVideoPromptView> {
  return invoke<AssetVideoPromptView>("asset_video_prompt_set", {
    request: { projectId, assetId, promptText },
  });
}

export function getProductionAuditSummary(projectId: string): Promise<ProductionAuditSummary> {
  return invoke<ProductionAuditSummary>("production_audit_summary", { request: { projectId } });
}

export function getProductionAuditRecentActivity(projectId: string, limit = 50): Promise<ProductionAuditActivity[]> {
  return invoke<ProductionAuditActivity[]>("production_audit_recent_activity", { request: { projectId, limit } });
}

export function getProductionAuditLineage(request: ProductionAuditLineageRequest): Promise<ProductionAuditLineage> {
  return invoke<ProductionAuditLineage>("production_audit_lineage", { request });
}

export function getProductionAuditSnapshotDetail(
  request: ProductionAuditSnapshotDetailRequest,
): Promise<ProductionAuditSnapshotDetail | null> {
  return invoke<ProductionAuditSnapshotDetail | null>("production_audit_snapshot_detail", { request });
}

export function getProductionAuditIntegrity(projectId: string): Promise<ProductionAuditIntegrity> {
  return invoke<ProductionAuditIntegrity>("production_audit_integrity", { request: { projectId } });
}

export function listAssetVersions(projectId: string, assetId: string): Promise<AssetVersionView[]> {
  return invoke<AssetVersionView[]>("asset_versions_list", { projectId, assetId });
}

export function listAssetRelations(projectId: string, assetId: string): Promise<AssetRelationView[]> {
  return invoke<AssetRelationView[]>("asset_relations_list", { projectId, assetId });
}

export function listGenerationToolUsages(projectId: string, generationId: string): Promise<GenerationToolUsageView[]> {
  return invoke<GenerationToolUsageView[]>("generation_tool_usage_list", { projectId, generationId });
}

export function listGenerationAssetVersionLinks(
  projectId: string,
  generationId: string,
): Promise<GenerationAssetVersionView[]> {
  return invoke<GenerationAssetVersionView[]>("generation_asset_version_link_list", { projectId, generationId });
}

export function createAssetTag(projectId: string, name: string): Promise<AssetTag> {
  return invoke<AssetTag>("asset_tag_create", { projectId, name });
}

export function assignAssetTag(projectId: string, assetId: string, tagId: string): Promise<void> {
  return invoke<void>("asset_tag_assign", { projectId, assetId, tagId });
}

export function removeAssetTag(projectId: string, assetId: string, tagId: string): Promise<void> {
  return invoke<void>("asset_tag_remove", { projectId, assetId, tagId });
}

export function setAssetFavorite(projectId: string, assetId: string, favorite: boolean): Promise<void> {
  return invoke<void>("asset_set_favorite", { projectId, assetId, favorite });
}

export function listProjectTemplates(): Promise<ProjectTemplate[]> {
  return invoke<ProjectTemplate[]>("project_template_list");
}

export function updateProjectTemplate(
  templateId: string,
  name: string,
  description?: string,
): Promise<ProjectTemplate> {
  return invoke<ProjectTemplate>("project_template_update", { templateId, name, description });
}

export function deleteProjectTemplate(templateId: string): Promise<void> {
  return invoke<void>("project_template_delete", { templateId });
}

export function createProjectFromTemplate(
  templateId: string,
  name: string,
  description?: string,
): Promise<TemplateProjectResult> {
  return invoke<TemplateProjectResult>("project_template_create_project", { templateId, name, description });
}
