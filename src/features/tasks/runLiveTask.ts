import type { ProductRun } from "../../product/types";
import type { TaskView } from "../../types/task";

/** Only report live progress from a task carried by this exact run's projection. */
export function selectRunLiveTask(run: ProductRun | null | undefined, tasks: TaskView[]): TaskView | undefined {
  if (run?.status !== "RUNNING") return undefined;
  const taskIds = new Set(run.ref.source === "task" ? [run.ref.id]
    : run.detail?.inputs.flatMap(input => input.taskId ? [input.taskId] : []) ?? []);
  return tasks.find(task => task.projectId === run.projectId && taskIds.has(task.id)
    && ["QUEUED", "RUNNING", "COLLECTING", "PREPARING", "CANCEL_REQUESTED"].includes(task.status));
}
