import { create } from "zustand";
import type { TaskStatus, TaskView } from "../types/task";

interface TaskListRequest {
  projectId: string;
  before: ReadonlyMap<string, TaskView>;
}

interface TaskState {
  currentTask?: TaskView;
  recentTasks: TaskView[];
  listRequest?: TaskListRequest;
  beginRecentTasksRequest: (projectId: string) => TaskListRequest;
  setRecentTasks: (tasks: TaskView[], request: TaskListRequest) => void;
  upsertTask: (task: TaskView) => void;
  adoptCreatedTask: (task: TaskView) => void;
  clear: () => void;
}

export interface TaskStoreSnapshot {
  currentTask?: TaskView;
  recentTasks: TaskView[];
}

// Mirrors the Rust task transition graph. A retry creates a different Task ID;
// cancellation may still advance to COLLECTING if execution has already finished.
const phase: Record<TaskStatus, number> = {
  CREATED: 0, VALIDATING: 1, PREPARING: 2, QUEUED: 3, RUNNING: 4,
  CANCEL_REQUESTED: 5, COLLECTING: 6, SUCCEEDED: 7, FAILED: 7, CANCELLED: 7,
};
// The backend snapshot includes every active task, even beyond the history limit.
function boundRecent(tasks: TaskView[]): TaskView[] {
  let history = 0;
  return tasks.filter(task => phase[task.status] < 7 || history++ < 50);
}

function mergeTask(current: TaskView | undefined, incoming: TaskView, preferCurrentOnTie = false): TaskView {
  if (!current || current.projectId !== incoming.projectId) return incoming;
  const oldPhase = phase[current.status];
  const newPhase = phase[incoming.status];
  if (oldPhase > newPhase || (oldPhase === 7 && current.status !== incoming.status)) return current;
  if (oldPhase === newPhase && preferCurrentOnTie) {
    // List views add persisted results; live events carry status and progress.
    return incoming.outputAssetIds?.length && !current.outputAssetIds?.length
      ? { ...current, outputAssetIds: incoming.outputAssetIds }
      : current;
  }
  return current.status === incoming.status && !incoming.outputAssetIds?.length && current.outputAssetIds?.length
    ? { ...incoming, outputAssetIds: current.outputAssetIds }
    : incoming;
}

export function adoptCreatedTaskState(snapshot: TaskStoreSnapshot, createdTask: TaskView): TaskStoreSnapshot {
  const existing = snapshot.recentTasks.find(item => item.id === createdTask.id && item.projectId === createdTask.projectId);
  if (existing) return { recentTasks: snapshot.recentTasks, currentTask: existing };
  return { recentTasks: boundRecent([createdTask, ...snapshot.recentTasks]), currentTask: createdTask };
}

export const useTaskStore = create<TaskState>((set, get) => ({
  recentTasks: [],
  beginRecentTasksRequest: (projectId) => {
    const request = {
      projectId,
      before: new Map(get().recentTasks.filter(t => t.projectId === projectId).map(t => [t.id, t])),
    };
    set({ listRequest: request });
    return request;
  },
  setRecentTasks: (tasks, request) => set((state) => {
    if (state.listRequest !== request) return state;
    const current = state.recentTasks.filter(t => t.projectId === request.projectId);
    const latest = new Map(current.map(t => [t.id, t]));
    const fetched = new Map(tasks.filter(t => t.projectId === request.projectId).map(t => [t.id, t]));
    const recentTasks = boundRecent([
      // Include tasks first observed via the live stream during this request.
      ...current.filter(t => !fetched.has(t.id) && request.before.get(t.id) !== t),
      ...Array.from(fetched.values(), t => {
        const existing = latest.get(t.id);
        return mergeTask(existing, t, existing !== request.before.get(t.id));
      }),
    ]);
    return {
      listRequest: undefined,
      recentTasks,
      currentTask: recentTasks.find(t => t.id === state.currentTask?.id && t.projectId === state.currentTask?.projectId)
        ?? recentTasks[0],
    };
  }),
  upsertTask: (incoming) => set((state) => {
    const existing = state.recentTasks.find(t => t.id === incoming.id && t.projectId === incoming.projectId);
    const task = mergeTask(existing, incoming);
    if (existing && existing === task) return state;
    const recentTasks = boundRecent([task, ...state.recentTasks.filter(t => t.id !== task.id)]);
    const selected = state.currentTask;
    return { recentTasks, currentTask: recentTasks.find(t => t.id === selected?.id && t.projectId === selected?.projectId) ?? task };
  }),
  adoptCreatedTask: (task) => set((state) => adoptCreatedTaskState(state, task)),
  clear: () => set({ currentTask: undefined, recentTasks: [], listRequest: undefined }),
}));
