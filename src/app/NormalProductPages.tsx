import { lazy, useRef } from "react";
import { useStudioStore } from "../stores/studioStore";
import type { AppRoute } from "./routes/types";
import type { ProjectView } from "../types/project";
import type { ComfyStatus } from "../types/comfy";
import { normalRuns } from "../features/runs/runsModel";

import { createBoardDraftSession, type BoardDraftSession } from "../features/shots/boardDraftSession";

const CreatePage = lazy(() => import("../features/create/CreatePage").then(({ CreatePage }) => ({ default: CreatePage })));
const StoryboardWorkbench = lazy(() => import("../features/create/StoryboardWorkbench").then(({ StoryboardWorkbench }) => ({ default: StoryboardWorkbench })));
const LibraryPage = lazy(() => import("../features/library/LibraryPage").then(({ LibraryPage }) => ({ default: LibraryPage })));
const StoryboardBatchDialog=lazy(()=>import("../features/shots/StoryboardBatchDialog").then(m=>({default:m.StoryboardBatchDialog})));
const FolderBatchImportDialog=lazy(()=>import("../features/shots/FolderBatchImportPanel").then(m=>({default:m.FolderBatchImportDialog})));
const RunsPage = lazy(() => import("../features/runs/RunsPage").then(({ RunsPage }) => ({ default: RunsPage })));

interface Props {
  project?: ProjectView;
  runtime?: ComfyStatus;
  route: AppRoute;
  navigate: (route: AppRoute) => unknown;
  onDirtyChange: (dirty: boolean) => void;
}

/** Route composition only. The outer application Suspense and DOM host stay unchanged. */
export function NormalProductPages({ project: activeProject, runtime, route, navigate, onDirtyChange }: Props) {
  // Shot links and Library returns keep the same workbench mounted. The exact
  // canonical Shot route still owns the embedded Create controller and draft guard.
  const storyboard = route.kind === "create" && route.stage === "video";
  const boardSessions = useRef(new Map<string, BoardDraftSession>());
  function boardSession(projectId: string) {
    const existing = boardSessions.current.get(projectId);
    if (existing) return existing;
    const created = createBoardDraftSession(projectId, useStudioStore.getState().setBoardDraftDirty);
    boardSessions.current.set(projectId, created);
    return created;
  }
  return <>
    {activeProject && route.kind === "create" && storyboard && <StoryboardWorkbench key={activeProject.id} route={route} runtime={runtime} navigate={navigate} onDirtyChange={onDirtyChange} renderBatch={props=><StoryboardBatchDialog {...props}/>} renderFolderImport={props=><FolderBatchImportDialog {...props} boardSession={boardSession(props.projectId)}/>} renderRuns={(runRoute, inlineNavigate) => <RunsPage route={runRoute} navigate={inlineNavigate} />} />}
    {activeProject && route.kind === "create" && !storyboard && <CreatePage key={activeProject.id} route={route} runtime={runtime} navigate={navigate} onDirtyChange={onDirtyChange} />}
    {activeProject && route.kind === "library" && <LibraryPage key={activeProject.id} route={route} navigate={navigate} onDirtyChange={onDirtyChange} />}
    {activeProject && normalRuns(route) && route.kind === "runs" && <RunsPage key={activeProject.id} route={route} navigate={navigate} />}
  </>;
}
