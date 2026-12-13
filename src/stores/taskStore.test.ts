import { describe, expect, it } from "vitest";
import { adoptCreatedTaskState, useTaskStore } from "./taskStore";
import type { TaskView } from "../types/task";

function task(status: TaskView["status"], id = "tsk-test"): TaskView {
  return {
    id,
    projectId: "prj_test",
    status,
    progress: { mode: "indeterminate" },
    createdAt: "2026-08-06T00:00:00Z",
    outputAssetIds: [],
  };
}

describe("adoptCreatedTaskState", () => {
  it("adopts the command response when the event stream has not seen the task", () => {
    const created = task("CREATED");
    const result = adoptCreatedTaskState({ recentTasks: [] }, created);

    expect(result.currentTask).toBe(created);
    expect(result.recentTasks).toEqual([created]);
  });

  it("keeps a RUNNING event instead of regressing to CREATED", () => {
    const running = task("RUNNING");
    const result = adoptCreatedTaskState(
      { currentTask: running, recentTasks: [running] },
      task("CREATED"),
    );

    expect(result.currentTask).toBe(running);
    expect(result.recentTasks).toEqual([running]);
  });

  it("keeps a SUCCEEDED event instead of regressing to CREATED", () => {
    const succeeded = task("SUCCEEDED");
    const result = adoptCreatedTaskState(
      { currentTask: succeeded, recentTasks: [succeeded] },
      task("CREATED"),
    );

    expect(result.currentTask).toBe(succeeded);
    expect(result.recentTasks).toEqual([succeeded]);
  });
});

describe("versioned recent-task requests", () => {
  it("does not apply a superseded list and updates selected task from the accepted list", () => {
    const store = useTaskStore.getState();
    store.clear();
    const first = store.beginRecentTasksRequest("prj_test");
    const second = store.beginRecentTasksRequest("prj_test");
    const running = task("RUNNING");
    store.setRecentTasks([running], second);
    store.setRecentTasks([task("QUEUED")], first);
    expect(useTaskStore.getState().currentTask).toBe(running);
    expect(useTaskStore.getState().recentTasks).toEqual([running]);
  });

  it("preserves fresher step progress and accepts a retry with a new identity", () => {
    const store = useTaskStore.getState();
    store.clear();
    const original = task("RUNNING");
    store.upsertTask(original);
    const request = store.beginRecentTasksRequest("prj_test");
    const live = { ...original, progress: { mode: "step" as const, current: 3, total: 4 } };
    store.upsertTask(live);
    store.setRecentTasks([original], request);
    expect(useTaskStore.getState().currentTask).toBe(live);
    const done = task("FAILED");
    const retry = task("PREPARING", "tsk-retry");
    store.upsertTask(done);
    store.upsertTask(original);
    store.adoptCreatedTask(retry);
    expect(useTaskStore.getState().recentTasks).toEqual([retry, done]);
    expect(useTaskStore.getState().currentTask).toBe(retry);
  });
});

it("caps historical results without evicting older active tasks", () => {
  const store = useTaskStore.getState();
  store.clear();
  const active = task("RUNNING", "old-active");
  store.upsertTask(active);
  const request = store.beginRecentTasksRequest("prj_test");
  const history = Array.from({ length: 50 }, (_, i) => task("SUCCEEDED", `history-${i}`));
  store.setRecentTasks([...history, active], request);
  expect(useTaskStore.getState().currentTask).toBe(active);
  store.upsertTask(task("FAILED", "new-history"));
  expect(useTaskStore.getState().recentTasks).toContain(active);
  expect(useTaskStore.getState().recentTasks).toHaveLength(51);
});
