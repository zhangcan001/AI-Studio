import { describeTaskRecovery, useProjectTaskRecovery } from "../features/tasks/useProjectTaskRecovery";
import { NormalProductPages } from "./NormalProductPages";
import { useRuntimeStatusMonitor } from "./useRuntimeStatusMonitor";
import type { ComfyStatus } from "../types/comfy";
import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  getComfyStatus,
  getDesktopPreferences,
  listRecentTasks,
  getAsset,
  getStartupTaskRecovery,
  getProductionAdmissionStatus,
  listGenerationCatalog,
  listProjects,
  listShots,
  reconcileActiveTasks,
  refreshComfyCapabilities,
  saveDesktopPreferences,
  setAppUnsavedDraft,
} from "../services/tauriClient";
import { subscribeTaskUpdates } from "../services/taskEvents";
import { onAppEvent } from "../services/appEvents";
import { useTaskStore } from "../stores/taskStore";
import { useProjectStore } from "../stores/projectStore";
import { useWorkspaceResumeStore } from "../stores/workspaceResumeStore";
import type { RecipeViewModel } from "../types/generation";
import type { TemplateProjectResult } from "../types/organization";
import { bootstrap, type BootstrapState } from "./bootstrap";
import { WorkspaceErrorBoundary } from "./WorkspaceErrorBoundary";
import { creationProjectHasUnsavedDraft, storyboardDraftKeys, studioHasUnsavedDraft, useStudioStore } from "../stores/studioStore";
import type { ReusableGenerationDraft } from "../types/history";
import type { ProjectView } from "../types/project";
import type { ProductionAdmissionStatus } from "../types/productionQueue";
import { type Workspace } from "../types/workspaceResume";
import { toUserMessage } from "../i18n/errorMessages";
import { comfyStatusLabel, projectDisplayName } from "../i18n/statusLabels";
import { StartupScreen } from "./StartupScreen";
import { invalidateRuns } from "../product/runInvalidation";
import { ShellHost } from "./ShellHost";
import { ProjectOverviewPage } from "./v3/ProjectOverviewPage";
import {
  defaultStudioSectionForWorkspace,
  studioRouteForSection,
  type StudioSection,
} from "./studioNavigation";
import { useAppRoute } from "./routes/useAppRoute";
import { useDraftConfirmation } from "./routes/useDraftConfirmation";
import { GlobalConfirmHost } from "../components/GlobalConfirmHost";
import { fromLegacyLocation, toLegacyLocation, type LegacyLocation } from "./routes/legacyAdapter";
import { readRouteResume, resolveResume, validateResumeChildren } from "./routes/resumeAdapter";
import { productClient } from "../product/client";
import { routeProjectId, type AppRoute } from "./routes/types";
import "./App.css";
import "../styles/studioTokens.css";
import "../styles/uiPolish.css";
import "../styles/studioQuality.css";

const TaskHistory = lazy(() => import("../features/tasks/TaskHistory").then(({ TaskHistory }) => ({ default: TaskHistory })));
const ProjectWorkspace = lazy(() => import("../features/projects/ProjectWorkspace").then(({ ProjectWorkspace }) => ({ default: ProjectWorkspace })));
const GeneratorSettingsPage = lazy(() => import("../features/generators/GeneratorSettingsPage").then(({ GeneratorSettingsPage }) => ({ default: GeneratorSettingsPage })));
const SettingsWorkspace = lazy(() => import("../features/settings/SettingsWorkspace").then(({ SettingsWorkspace }) => ({ default: SettingsWorkspace })));

function keepsNativeContextMenu(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  return target instanceof HTMLInputElement
    || target instanceof HTMLTextAreaElement
    || target instanceof HTMLSelectElement
    || target.closest('[contenteditable="true"]') !== null;
}

// Reuse the existing compatibility facade at its established application importer.
// Stable use-case ports are composition dependencies, not a new IPC/client layer.
const taskRecoveryServices = { listRecentTasks, reconcileActiveTasks };

export function preservesCreateDraftForSettings(current: AppRoute, next: AppRoute, savedScope?: string) {
  if (current.kind === "create" && next.kind === "project-settings" && next.section === "generators") return next.projectId === current.projectId
    && savedScope === `${current.projectId}:${current.shotId ?? ""}:${current.stage}`;
  if (current.kind === "create" && next.kind === "library") return next.projectId === current.projectId
    && savedScope === `${current.projectId}:${current.shotId ?? ""}:${current.stage}`;
  return current.kind === "create" && next.kind === "system-settings"
    && (next.section === "advanced-workflows" || next.section === "general")
    && next.returnTo?.kind === "create"
    && next.returnTo.projectId === current.projectId && next.returnTo.shotId === current.shotId
    && next.returnTo.stage === current.stage && next.returnTo.surface === current.surface
    && savedScope === `${current.projectId}:${current.shotId ?? ""}:${current.stage}`;
}

/** A preserved Create draft does not imply that separate row drafts were saved. */
export function leavesStoryboardWithDrafts(current: AppRoute, next: AppRoute) {
  return current.kind==="create" && (next.kind!=="create"||next.projectId!==current.projectId)
    && storyboardDraftKeys(useStudioStore.getState(),current.projectId).length>0;
}

// Send the first transition immediately and serialize subsequent changes. A
// delayed clean notification must never arrive after a newer dirty one.
export function desktopDraftPublisher(send: (dirty: boolean) => Promise<void>) {
  let requested: boolean | undefined;
  let sending = false;
  return function publish(dirty: boolean) {
    if (requested === dirty) return;
    requested = dirty;
    if (sending) return;
    sending = true;
    const flush = (value: boolean) => {
      void send(value).catch(() => { /* outside Tauri */ }).finally(() => {
        if (requested !== undefined && requested !== value) flush(requested);
        else sending = false;
      });
    };
    flush(dirty);
  };
}

function App() {
  const { confirm: confirmDraftDiscard, dialog: draftConfirmation } = useDraftConfirmation();
  const { route, navigate: dispatchNavigate, restore, back, switchProject, previewBack, previewProject } = useAppRoute();
  const navigationInFlight = useRef(false);
  const currentRouteRef = useRef(route);
  currentRouteRef.current = route;
  const location = useMemo(() => toLegacyLocation(route), [route]);
  const workspace = location.workspace;
  const activeStudioSection = location.section ?? defaultStudioSectionForWorkspace(workspace);
  const resumeShotId = location.shotId;
  const focusedTaskId = location.taskId;
  const focusedCollectionFilter = location.collectionFilter;
  const [shotDraftDirty, setShotDraftDirty] = useState(false);
  const publishDraftFlag = useMemo(() => desktopDraftPublisher(setAppUnsavedDraft), []);
  const desktopNotificationsRef = useRef(true);
  const [desktopPrefs, setDesktopPrefs] = useState<import("../types/settings").DesktopPreferences>();
  useEffect(() => {
    void getDesktopPreferences()
      .then((prefs) => {
        desktopNotificationsRef.current = prefs.desktopNotifications;
        setDesktopPrefs(prefs);
      })
      .catch(() => { /* fallback default */ });
    return onAppEvent("ai-studio:desktop-prefs-changed", (next) => {
      desktopNotificationsRef.current = next.desktopNotifications;
      setDesktopPrefs(next);
    });
  }, []);
  const dismissOnboarding = useCallback(() => {
    const next: import("../types/settings").DesktopPreferences = {
      autoFreeVramBetweenItems: desktopPrefs?.autoFreeVramBetweenItems ?? false,
      transientRetryLimit: desktopPrefs?.transientRetryLimit ?? 0,
      desktopNotifications: desktopPrefs?.desktopNotifications ?? true,
      onboardingDismissed: true,
    };
    setDesktopPrefs(next);
    void saveDesktopPreferences(next)
      .then((saved) => {
        desktopNotificationsRef.current = saved.desktopNotifications;
        setDesktopPrefs(saved);
      })
      .catch(() => { /* ignore */ });
  }, [desktopPrefs]);
  useLayoutEffect(() => {
    const update = () => publishDraftFlag(shotDraftDirty || studioHasUnsavedDraft(useStudioStore.getState()));
    update();
    return useStudioStore.subscribe(update);
  }, [shotDraftDirty, publishDraftFlag]);
  const [bootstrapState, setBootstrapState] = useState<BootstrapState | null>(null);
  const applyRuntimeStatus = useCallback((status?: ComfyStatus) => {
    setBootstrapState(current => {
      if (!current) return current;
      if (!status) return { ...current, comfy: { ...current.comfy, status: "OFFLINE" } };
      if (status.runtimeGeneration !== undefined && current.comfy.runtimeGeneration !== undefined && status.runtimeGeneration < current.comfy.runtimeGeneration) return current;
      return { ...current, comfy: status };
    });
  }, []);
  useRuntimeStatusMonitor(Boolean(bootstrapState), applyRuntimeStatus, getComfyStatus);
  const [startupError, setStartupError] = useState<string | null>(null);
  const [startupAttempt, setStartupAttempt] = useState(0);
  const [catalog, setCatalog] = useState<RecipeViewModel[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [taskEventError, setTaskEventError] = useState<string | undefined>();
  const [connectionLoading, setConnectionLoading] = useState(false);
  const [capabilityLoading, setCapabilityLoading] = useState(false);
  const [productionAdmission, setProductionAdmission] = useState<ProductionAdmissionStatus>({ busy: false });
  const projects = useProjectStore((state) => state.projects);
  const activeProjectId = routeProjectId(route);
  const activeProject = projects.find((project) => project.id === activeProjectId);
  const { recentTasks, projectContextLoading, reconciling, recoveryNotice, setRecoveryNotice, reconcileTasks } = useProjectTaskRecovery(activeProjectId, setError, taskRecoveryServices);
  const [startupRecoveryNotice, setStartupRecoveryNotice] = useState<string | null>(null);
  const displayedRecoveryNotice = recoveryNotice ?? startupRecoveryNotice;
  const prevTaskStatusesRef = useRef<Map<string, string>>(new Map());
  useEffect(() => {
    const prev = prevTaskStatusesRef.current;
    for (const task of recentTasks) {
      const previousStatus = prev.get(task.id);
      prev.set(task.id, task.status);
      if (
        previousStatus &&
        ["PENDING", "PREPARING", "QUEUED", "RUNNING", "COLLECTING"].includes(previousStatus) &&
        ["SUCCEEDED", "FAILED"].includes(task.status) &&
        desktopNotificationsRef.current &&
        typeof Notification !== "undefined" &&
        (document.visibilityState === "hidden" || !document.hasFocus())
      ) {
        const title = task.status === "SUCCEEDED" ? "AI Studio · 生成完成" : "AI Studio · 生成失败";
        const body = task.status === "SUCCEEDED"
          ? "视频生成任务已完成，点击返回审片与选用。"
          : (task.error?.message || "任务执行失败，请返回查看原因或重试。");
        if (Notification.permission === "granted") {
          new Notification(title, { body });
        } else if (Notification.permission === "default") {
          void Notification.requestPermission().then((perm) => {
            if (perm === "granted") new Notification(title, { body });
          });
        }
      }
    }
  }, [recentTasks]);
  const projectLoading = useProjectStore((state) => state.loading);
  const projectError = useProjectStore((state) => state.error);
  const setProjects = useProjectStore((state) => state.setProjects);
  const setProjectLoading = useProjectStore((state) => state.setLoading);
  const setProjectError = useProjectStore((state) => state.setError);
  const loadWorkspaceResume = useWorkspaceResumeStore((state) => state.load);
  useEffect(() => {
    if (activeProjectId) useProjectStore.getState().setActiveProject(activeProjectId);
  }, [activeProjectId]);

  const refreshProductionAdmission = useCallback(async () => {
    try {
      setProductionAdmission(await getProductionAdmissionStatus());
    } catch (admissionError: unknown) {
      setError(toUserMessage(admissionError));
    }
  }, []);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    let admissionRefreshTimer: number | undefined;

    const taskFacts = new Map<string, { status: string; outputs: string; error?: string; promptId?: string }>();
    void subscribeTaskUpdates((task) => {
      const key = task.projectId + ":" + task.id;
      const before = taskFacts.get(key);
      const current = { status: task.status, outputs: JSON.stringify(task.outputAssetIds ?? []), error: task.error?.code, promptId: task.promptId };
      taskFacts.delete(key);
      taskFacts.set(key, current);
      if (taskFacts.size > 256) taskFacts.delete(taskFacts.keys().next().value!);
      const kind = !before ? "membership" : before.outputs !== current.outputs ? "result"
        : before.status !== current.status || before.error !== current.error || before.promptId !== current.promptId ? "status" : "progress";
      invalidateRuns(task.projectId, { kind, statusOnly: kind === "progress" || (kind === "status" && !["SUCCEEDED", "FAILED", "CANCELLED"].includes(task.status)), library: kind === "result" });
      if (kind !== "progress") {
        if (admissionRefreshTimer !== undefined) window.clearTimeout(admissionRefreshTimer);
        admissionRefreshTimer = window.setTimeout(() => void refreshProductionAdmission(), 1_000);
      }
      const currentProjectId = useProjectStore.getState().activeProjectId;
      if (!currentProjectId || task.projectId !== currentProjectId) return;
      useTaskStore.getState().upsertTask(task);
    })
      .then((cleanup) => {
        if (cancelled) cleanup();
        else {
          unlisten = cleanup;
        }
      })
      .catch(() => {
        if (!cancelled) {
          setTaskEventError("任务事件通道不可用");
        }
      });

    let recoveryTimer: number | undefined;
    const readStartupRecovery = async () => {
      try {
        const recovery = await getStartupTaskRecovery();
        if (cancelled) return;
        if (recovery.phase === "running") {
          setStartupRecoveryNotice("正在同步上次未完成的任务……");
          recoveryTimer = window.setTimeout(() => void readStartupRecovery(), 600);
          return;
        }
        const summary = recovery.report?.examined ? describeTaskRecovery(recovery.report) : "";
        setStartupRecoveryNotice(recovery.phase === "failed"
          ? [summary, "自动恢复未完成，待启动的生产没有恢复。可点击「重新同步任务」。"].filter(Boolean).join(" ")
          : summary || null);
      } catch {
        if (!cancelled) setStartupRecoveryNotice("暂时无法读取上次任务的恢复状态，可点击「重新同步任务」。");
      }
    };

    void Promise.all([bootstrap(), listGenerationCatalog()])
      .then(([state, recipes]) => {
        if (!cancelled) {
          setBootstrapState(state);
          setStartupError(null);
          setCatalog(recipes);
          void readStartupRecovery();
        }
      })
      .catch((bootstrapError: unknown) => {
        if (!cancelled) {
          setStartupError(toUserMessage(bootstrapError));
        }
      });

    return () => {
      cancelled = true;
      if (admissionRefreshTimer !== undefined) window.clearTimeout(admissionRefreshTimer);
      if (recoveryTimer !== undefined) window.clearTimeout(recoveryTimer);
      unlisten?.();
    };
  }, [refreshProductionAdmission, startupAttempt]);

  useEffect(() => {
    void refreshProductionAdmission();
  }, [refreshProductionAdmission]);

  useEffect(() => {
    let cancelled = false;
    setProjectLoading(true);
    void Promise.all([listProjects(), loadWorkspaceResume()])
      .then(async ([nextProjects, resume]) => {
        if (cancelled) return;
        const initial = resolveResume(readRouteResume(), resume, nextProjects.map((project) => project.id));
        const initialProjectId = routeProjectId(initial);
        setProjects(nextProjects, initialProjectId ?? "");
        const checked = await validateResumeChildren(initial, {
          shotIds: async (projectId) => (await listShots(projectId)).map((shot) => shot.id),
          runExists: async (projectId, run) => { await productClient.run.get(projectId, run); },
          resourceExists: async (projectId, resource) => { await productClient.library.get(projectId, resource); },
          assetExists: async (projectId, assetId) => { await getAsset(projectId, assetId); },
        }).catch((resumeError: unknown) => {
          if (!cancelled) setError(toUserMessage(resumeError));
          return initial;
        });
        if (!cancelled) {
          if (initial.kind === "runs" && initial.run && checked.kind === "runs" && !checked.run) setError("运行已不存在或不可访问。请从列表选择其他运行。");
          if (initial.kind === "library" && initial.resource && checked.kind === "library" && !checked.resource) setError("资源不存在或不可访问，已返回资源列表。");
          restore(checked);
        }
      })
      .catch((loadError: unknown) => {
        if (!cancelled) {
          const message = toUserMessage(loadError);
          setProjectError(message);
          setError(message);
        }
      })
      .finally(() => {
        if (!cancelled) setProjectLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [loadWorkspaceResume, setProjectError, setProjectLoading, setProjects, restore]);

  const hasRowDrafts = () => Boolean(activeProjectId && storyboardDraftKeys(useStudioStore.getState(),activeProjectId).length);
  const rowLeaveMessage = "分镜有未保存的草稿，尚未写入镜头。继续离开？分镜行草稿仅在本次会话保留；其他未保存的创作修改会放弃。";
  async function commitNavigation(next: AppRoute, commit: () => void, replaceCreationDraft = false) {
    const owner = currentRouteRef.current;
    const targetProject = routeProjectId(next);
    const fromProject = routeProjectId(owner) ?? activeProjectId;
    const targetExists = () => !targetProject || useProjectStore.getState().projects.some(project => project.id === targetProject);
    if (!targetExists()) { setError("目标项目不存在或已不可用。"); return false; }
    if (navigationInFlight.current) return false;
    navigationInFlight.current = true;
    try {
      const studio = useStudioStore.getState();
      const differentProject = Boolean(targetProject && targetProject !== fromProject);
      const nextLegacy = toLegacyLocation(next);
      const preserves = preservesCreateDraftForSettings(owner, next, studio.creationLabReturn?.scope);
      const leavesView = nextLegacy.workspace !== "shots" || targetProject !== fromProject
        || nextLegacy.shotId !== resumeShotId || nextLegacy.section !== activeStudioSection
        || (next.kind === "create" && owner.kind === "create" && next.stage !== owner.stage);
      const creationDirty = Boolean(fromProject && creationProjectHasUnsavedDraft(studio, fromProject));
      const rowsDirty = hasRowDrafts();
      const confirmLoss = (replaceCreationDraft && creationDirty) || leavesStoryboardWithDrafts(owner, next) || (differentProject && (creationDirty || rowsDirty || shotDraftDirty))
        || (!preserves && leavesView && (shotDraftDirty || creationDirty));
      if (confirmLoss) {
        const warning = rowsDirty ? rowLeaveMessage
          : owner.kind === "library" ? "当前页面还有未保存的修改。离开会放弃这些修改，是否继续？"
          : owner.kind === "project-settings" && owner.section === "generators" ? "当前生成器设置有未保存的修改。离开会放弃这些修改，是否继续？"
          : "当前项目有未保存的创作修改。继续会放弃这些修改，是否继续？";
        if (!await confirmDraftDiscard(warning)) return false;
      }
      // Never apply a delayed confirmation to a different navigation or deleted project.
      if (currentRouteRef.current !== owner || !targetExists()) return false;
      const live = useStudioStore.getState();
      if (differentProject && targetProject) {
        live.resetDraft(fromProject);
        useTaskStore.getState().clear();
        useProjectStore.getState().setActiveProject(targetProject);
      } else if (confirmLoss && !preserves && creationDirty && fromProject) {
        live.discardCreationProject(fromProject);
      }
      commit();
      return true;
    } finally { navigationInFlight.current = false; }
  }
  function navigate(next: AppRoute) {
    return commitNavigation(next, () => dispatchNavigate(next));
  }
  function navigateLegacy(target: LegacyLocation) {
    const projectId = target.projectId ?? activeProjectId ?? useProjectStore.getState().activeProjectId;
    if (projectId && !projects.some((project) => project.id === projectId)) {
      setError("目标项目不存在或已不可用。");
      return;
    }
    // Explicit user navigation event, not an effect syncing legacy state back.
    const next = fromLegacyLocation({ ...target, projectId });
    return navigate(next.kind === "system-settings" ? { ...next, returnTo: route.kind === "system-settings" ? route.returnTo : route } : next);
  }

  function navigateToWorkspace(nextWorkspace: Workspace) {
    navigateLegacy({ workspace: nextWorkspace });
  }

  function navigateToStudioSection(section: StudioSection) {
    const target = studioRouteForSection(section);
    navigateLegacy(target);
  }

  function openShot(shotId: string, section: StudioSection = "creation") { navigateLegacy({ workspace: "shots", section, shotId }); }
  async function openProject(projectId: string, destination?: Workspace, section?: StudioSection) {
    if (destination) { await navigateLegacy({ projectId, workspace: destination, section }); return; }
    await commitNavigation(previewProject(projectId), () => { setError(null); switchProject(projectId); });
  }
  function openProductionQueue() {
    navigateLegacy({ projectId: productionAdmission.projectId, workspace: "shots", section: "production", batchId: productionAdmission.batchId });
  }

  async function reconnectComfy() {
    setConnectionLoading(true);
    setError(null);
    try {
      const comfy = await getComfyStatus();
      applyRuntimeStatus(comfy);
    } catch (connectionError: unknown) {
      setError(toUserMessage(connectionError));
    } finally {
      setConnectionLoading(false);
    }
  }

  function retryStartup() {
    setBootstrapState(null);
    setStartupError(null);
    setError(null);
    setStartupAttempt((attempt) => attempt + 1);
  }

  async function refreshCapabilities() {
    setCapabilityLoading(true);
    setError(null);
    try {
      const capability = await refreshComfyCapabilities();
      setBootstrapState((current) =>
        current ? { ...current, comfy: { ...current.comfy, capability } } : current,
      );
    } catch (refreshError: unknown) {
      setError(toUserMessage(refreshError));
    } finally {
      setCapabilityLoading(false);
    }
  }

  async function refreshRuntimeAfterEndpoint() {
    try {
      const [nextComfy, nextCatalog] = await Promise.all([getComfyStatus(), listGenerationCatalog()]);
      applyRuntimeStatus(nextComfy);
      setCatalog(nextCatalog);
    } catch (refreshError: unknown) {
      setError(toUserMessage(refreshError));
    }
  }

  function loadHistoricalInputs(draft: ReusableGenerationDraft) {
    if (!activeProjectId || draft.projectId !== activeProjectId) {
      setError("当前任务属于其他项目，请先切换到对应项目。");
      return;
    }
    const workflow = catalog.find(
      (recipe) =>
        recipe.workflowVersionId === draft.workflowVersionId && recipe.recipeId === draft.recipeId,
    );
    if (!workflow) {
      setError("当前工作流版本已不在运行目录中，请刷新工作流列表。");
      return;
    }
    if (!workflow.outputTypes?.includes("video")) {
      setError("当前产品仅支持视频工作流复用，图片工作流已停用。");
      return;
    }
    const next = { kind: "create", projectId: activeProjectId, stage: "video" } as const;
    void commitNavigation(next, () => {
      // Do not change the live editor before the transition has been approved.
      dispatchNavigate(next);
      const studio = useStudioStore.getState();
      studio.loadDraft(workflow, draft.values, draft.modelVersionId ?? undefined, draft.promptVersionId ?? undefined);
      studio.setReuseProvenance({ workflowName: draft.workflowName, createdAt: draft.createdAt });
      setError(null);
    }, true);
  }

  function handleProjectUpdated(project: ProjectView) {
    useProjectStore.getState().upsertProject(project);
    setError(null);
  }

  function handleProjectRestored(project: ProjectView) {
    useProjectStore.getState().upsertProject(project);
    navigate(fromLegacyLocation({ projectId: project.id, workspace: "shots", section: "creation" }));
  }

  async function handleTemplateProjectCreated(result: TemplateProjectResult) {
    useProjectStore.getState().upsertProject(result.project);
    if (!await navigate({ kind: "create", projectId: result.project.id, stage: "video" })) return;
    const workflow = catalog.find((item) => item.workflowVersionId === result.workflowVersionId && item.recipeId === result.recipeId);
    if (!workflow) {
      setError("模板项目已创建，但工作流当前不可用。");
      return;
    }
    useStudioStore.getState().loadDraft(workflow, result.values);
    setError(null);
  }

  const comfy = bootstrapState?.comfy;
  const isConnected = comfy?.status === "CONNECTED";
  const hasComfyCapabilityIssue = isConnected && !comfy?.capability;
  const showComfyWarning = Boolean(comfy && (!isConnected || hasComfyCapabilityIssue));
  const hasActiveTasks = recentTasks.some((task) =>
    ["CREATED", "VALIDATING", "PREPARING", "QUEUED", "RUNNING", "CANCEL_REQUESTED", "COLLECTING"]
    .includes(task.status),
  );


  const projectSelector = (
    <select
      aria-label="当前项目"
      value={activeProjectId ?? ""}
      onChange={(event) => openProject(event.target.value)}
      disabled={projectLoading || !projects.length || projectContextLoading}
    >
      {!activeProjectId && <option value="">{projectLoading ? "正在加载项目..." : "选择项目"}</option>}
      {projects.map((project) => <option key={project.id} value={project.id}>{projectDisplayName(project.id, project.name)}</option>)}
    </select>
  );

  if (!bootstrapState) {
    return <StartupScreen error={startupError} onRetry={retryStartup} />;
  }

  return (
    <div
      className="studio-context-guard"
      onContextMenu={(event) => {
        if (!keepsNativeContextMenu(event.target)) event.preventDefault();
      }}
    >
      {draftConfirmation}
      <GlobalConfirmHost />
      <ShellHost
        route={route}
        navigate={navigate}
        back={() => void commitNavigation(previewBack(), back)}
        projectName={activeProject ? projectDisplayName(activeProject.id, activeProject.name) : undefined}
        projectSelector={projectSelector}
        runtime={comfy}
      >
        <div className="app-main-content" id="app-main-content" tabIndex={-1}>

      {route.kind === "create" && productionAdmission.busy && (
        <section className="production-admission-banner" role="status" aria-live="polite">
          <div>
            <span className="section-label">生产队列正在运行</span>
            <strong>{productionAdmission.batchName ?? "生产队列"}</strong>
            <p>当前 GPU 正在执行生产任务{productionAdmission.activeTaskId ? `（任务 ${productionAdmission.activeTaskId}）` : ""}；可继续导入分镜或提交生成，新任务将排队等待。</p>
          </div>
          <button
            type="button"
            className="quiet-button"
            onClick={openProductionQueue}
            disabled={!productionAdmission.batchId || !productionAdmission.projectId}
          >
            查看队列
          </button>
        </section>
      )}

      {projectContextLoading && activeProject && (
        <p className="project-loading" role="status">正在加载项目...</p>
      )}
      {route.kind !== "system-settings" && showComfyWarning && (
        <section className="comfy-status-warning" role="status" aria-live="polite">
          <div>
            <span className="section-label">运行环境提醒</span>
            <strong>ComfyUI {comfyStatusLabel(comfy?.status)}</strong>
            <p>{hasComfyCapabilityIssue ? "已连接但节点能力尚未确认，请先完成运行时预检。" : "当前生成工作区不可用，请检查运行时端点。"}</p>
          </div>
          <button type="button" className="quiet-button" onClick={() => navigateToStudioSection("settings")}>打开设置</button>
        </section>
      )}

      {(hasActiveTasks || displayedRecoveryNotice) && (
        <section className="task-recovery-bar" aria-live="polite">
          <div>
            <span className="section-label">任务恢复</span>
            <p>{displayedRecoveryNotice ?? "启动后检测到尚未结束的任务。"}</p>
          </div>
          <div className="task-recovery-actions">
            <button type="button" onClick={() => void reconcileTasks()} disabled={reconciling}>
              {reconciling ? "正在同步..." : "重新同步任务"}
            </button>
            {!hasActiveTasks && displayedRecoveryNotice && (
              <button
                type="button"
                className="quiet-button banner-dismiss-btn"
                aria-label="关闭任务恢复提示"
                onClick={() => { setRecoveryNotice(null); setStartupRecoveryNotice(null); }}
              >
                ×
              </button>
            )}
          </div>
        </section>
      )}

      {!activeProject && projectError && <p className="error-message global-error">项目加载失败：{projectError}</p>}
      <Suspense fallback={<p className="workspace-loading" role="status">正在加载工作区...</p>}>
        <NormalProductPages project={activeProject} runtime={comfy} route={route} navigate={navigate} onDirtyChange={setShotDraftDirty} />
        {activeProject && (route.kind === "project" || (route.kind === "project-settings" && route.section === "advanced-project")) && (
          <WorkspaceErrorBoundary
            resetKey={activeProject.id}
            workspaceName="项目概览"
            onBackToAssets={() => navigateToWorkspace("assets")}
            onRetry={() => navigateToWorkspace("command-center")}
          >
            <ProjectOverviewPage
              key={activeProject.id}
              projectId={activeProject.id}
              navigate={navigate}
              onboardingDismissed={desktopPrefs ? desktopPrefs.onboardingDismissed : undefined}
              onDismissOnboarding={dismissOnboarding}
            />
          </WorkspaceErrorBoundary>
        )}
        {activeProject && route.kind === "project-settings" && route.section === "advanced-tasks" && (
          <TaskHistory
            projectId={activeProject.id}
            comfyConnected={isConnected}
            productionBusy={productionAdmission.busy}
            focusTaskId={focusedTaskId}
            initialAuditTaskId={route.auditTaskId}
            initialFilter={focusedCollectionFilter?.kind === "tasks" ? focusedCollectionFilter.status : undefined}
            onLoadInputs={loadHistoricalInputs}
            onOpenShot={(shotId) => openShot(shotId)}
          />
        )}
        {route.kind === "project-settings" && (route.section === "generators" || route.section === "advanced-workflows") && (
          <GeneratorSettingsPage key={route.projectId} projectId={route.projectId} navigate={navigate} onDirtyChange={setShotDraftDirty} />
        )}
        {(route.kind === "project-list" || (route.kind === "project-settings" && !["generators", "advanced-workflows", "advanced-project", "advanced-tasks"].includes(route.section))) && (
          <ProjectWorkspace
            showWorkflowSettings={false}
            projects={projects}
            activeProjectId={activeProjectId}
            catalog={catalog}
            onOpen={openProject}
            onProjectUpdated={handleProjectUpdated}
            onProjectRestored={handleProjectRestored}
            onTemplateProjectCreated={handleTemplateProjectCreated}
          />
        )}
        {route.kind === "system-settings" && (
          <SettingsWorkspace
            showWorkflowRepairStatus={true}
            projectId={activeProject?.id}
            initialTaskId={route.returnTo?.kind === "runs" && route.returnTo.run?.source === "task" ? route.returnTo.run.id : undefined}
            onOpenRun={(projectId, taskId) => void navigate({ kind: "runs", projectId, run: { source: "task", id: taskId } })}
            onOpenAudit={(projectId, taskId) => void navigate({ kind: "project-settings", projectId, section: "advanced-tasks", auditTaskId: taskId })}
            onOpenProjectGenerators={(projectId) => void navigate({ kind: "project-settings", projectId, section: "generators" })}
            comfy={comfy}
            connectionLoading={connectionLoading}
            capabilityLoading={capabilityLoading}
            onReconnect={() => void reconnectComfy()}
            onRefreshCapabilities={() => void refreshCapabilities()}
            onEndpointApplied={() => void refreshRuntimeAfterEndpoint()}
          />
        )}
      </Suspense>

      {taskEventError && (
        <div className="error-message global-error global-error-bar" role="alert">
          <span>{taskEventError}</span>
          <button type="button" className="banner-dismiss-btn" aria-label="关闭任务事件提示" onClick={() => setTaskEventError(undefined)}>×</button>
        </div>
      )}
      {error && (
        <div className="error-message global-error global-error-bar" role="alert">
          <span>提示：{error}</span>
          <button type="button" className="banner-dismiss-btn" aria-label="关闭错误提示" onClick={() => setError(null)}>×</button>
        </div>
      )}
        </div>
      </ShellHost>
    </div>
  );
}

export default App;
