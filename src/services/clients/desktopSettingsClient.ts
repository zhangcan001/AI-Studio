import { invokeCommand as invoke } from "../ipc";
import type { ComfyMemoryReleaseResult } from "../../types/comfy";
import type {
  DiagnosticsExport,
  DiagnosticsSummary,
  DiagnosticExecutionHealth,
  DiagnosticRecentFailure,
  DiagnosticTaskTimeline,
  RuntimeActivityStatus,
} from "../../types/diagnostics";
import type {
  ComfyEndpointTest,
  ComfyEnvironmentProfile,
  ComfyPreflightReport,
  ComfySettingsView,
  DataRootMigrationView,
  DesktopPreferences,
  RejectedCleanupResultView,
  StorageSummaryView,
} from "../../types/settings";
import type { WorkspaceResume } from "../../types/workspaceResume";

export function getComfySettings(): Promise<ComfySettingsView> {
  return invoke<ComfySettingsView>("comfy_get_settings");
}

export function testComfyConnection(
  endpoint: string,
  options?: { authHeader?: string; allowSystemProxy?: boolean },
): Promise<ComfyEndpointTest> {
  return invoke<ComfyEndpointTest>("comfy_test_connection", {
    endpoint,
    ...(options?.authHeader ? { authHeader: options.authHeader } : {}),
    ...(options?.allowSystemProxy !== undefined ? { allowSystemProxy: options.allowSystemProxy } : {}),
  });
}

export function saveComfyEndpoint(
  endpoint: string,
  options?: { authHeader?: string; clearAuthHeader?: boolean; allowSystemProxy?: boolean },
): Promise<ComfySettingsView> {
  return invoke<ComfySettingsView>("comfy_save_endpoint", {
    endpoint,
    ...(options?.authHeader ? { authHeader: options.authHeader } : {}),
    ...(options?.clearAuthHeader ? { clearAuthHeader: options.clearAuthHeader } : {}),
    ...(options?.allowSystemProxy !== undefined ? { allowSystemProxy: options.allowSystemProxy } : {}),
  });
}

export function getDesktopPreferences(): Promise<DesktopPreferences> {
  return invoke<DesktopPreferences>("desktop_preferences_get");
}

export function saveDesktopPreferences(preferences: DesktopPreferences): Promise<DesktopPreferences> {
  return invoke<DesktopPreferences>("desktop_preferences_save", { preferences });
}

export function setAppUnsavedDraft(dirty: boolean): Promise<void> {
  return invoke<void>("app_set_unsaved_draft", { dirty });
}

export function getStorageSummary(): Promise<StorageSummaryView> {
  return invoke<StorageSummaryView>("storage_summary_get");
}

export function pickAndSetDataRoot(migrateExisting = true): Promise<DataRootMigrationView | null> {
  return invoke<DataRootMigrationView | null>("storage_data_root_pick_and_set", {
    migrateExisting,
  });
}

export function resetDataRoot(): Promise<void> {
  return invoke<void>("storage_data_root_reset");
}

export function cancelPendingDataRootMigration(): Promise<void> {
  return invoke<void>("storage_data_root_cancel_migration");
}

export function openStorageDirectory(target: "data" | "logs" | "backups"): Promise<void> {
  return invoke<void>("storage_open_directory", { target });
}

export function checkpointDatabaseWal(): Promise<void> {
  return invoke<void>("storage_wal_checkpoint");
}

export function cleanupRejectedVideos(projectId: string): Promise<RejectedCleanupResultView> {
  return invoke<RejectedCleanupResultView>("storage_cleanup_rejected_videos", {
    projectId,
  });
}

export function listComfyEnvironmentProfiles(): Promise<ComfyEnvironmentProfile[]> {
  return invoke<ComfyEnvironmentProfile[]>("comfy_environment_profiles_list");
}

export function saveComfyEnvironmentProfile(
  profile: ComfyEnvironmentProfile,
  clearAuthHeader?: boolean,
): Promise<ComfyEnvironmentProfile> {
  return invoke<ComfyEnvironmentProfile>("comfy_environment_profile_save", {
    profile,
    ...(clearAuthHeader ? { clearAuthHeader: true } : {}),
  });
}

export function testComfyEnvironmentProfile(profileId: string): Promise<ComfyEndpointTest> {
  return invoke<ComfyEndpointTest>("comfy_environment_profile_test", { profileId });
}

export function deleteComfyEnvironmentProfile(profileId: string): Promise<void> {
  return invoke<void>("comfy_environment_profile_delete", { profileId });
}

export function applyComfyEnvironmentProfile(profileId: string): Promise<ComfySettingsView> {
  return invoke<ComfySettingsView>("comfy_environment_profile_apply", { profileId });
}

export function getWorkspaceResume(): Promise<WorkspaceResume> {
  return invoke<WorkspaceResume>("workspace_resume_get");
}

export function saveWorkspaceResume(workspaceResume: WorkspaceResume): Promise<WorkspaceResume> {
  return invoke<WorkspaceResume>("workspace_resume_save", { workspaceResume });
}

export function getComfyPreflight(): Promise<ComfyPreflightReport> {
  return invoke<ComfyPreflightReport>("comfy_preflight_current");
}

export function freeComfyMemory(): Promise<ComfyMemoryReleaseResult> {
  return invoke<ComfyMemoryReleaseResult>("comfy_free_memory");
}

export function getRuntimeActivityStatus(): Promise<RuntimeActivityStatus> {
  return invoke<RuntimeActivityStatus>("runtime_activity_status");
}

export function getDiagnosticsSummary(): Promise<DiagnosticsSummary> {
  return invoke<DiagnosticsSummary>("diagnostics_summary");
}

export function getDiagnosticsExecutionHealth(projectId: string): Promise<DiagnosticExecutionHealth> {
  return invoke<DiagnosticExecutionHealth>("diagnostics_execution_health", { projectId });
}

export function getDiagnosticsRecentFailures(projectId: string): Promise<DiagnosticRecentFailure[]> {
  return invoke<DiagnosticRecentFailure[]>("diagnostics_recent_failures", { projectId });
}

export function getDiagnosticsTaskTimeline(projectId: string, taskId: string): Promise<DiagnosticTaskTimeline> {
  return invoke<DiagnosticTaskTimeline>("diagnostics_task_timeline", { projectId, taskId });
}

export function exportDiagnostics(): Promise<DiagnosticsExport | null> {
  return invoke<DiagnosticsExport | null>("diagnostics_export");
}
