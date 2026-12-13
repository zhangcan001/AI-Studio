// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invalidateRuns } from "../../product/runInvalidation";
import { useRunActivity } from "./useRunActivity";
import { useRunReads } from "./useRunReads";

const api = vi.hoisted(() => ({ activitySummary: vi.fn(), page: vi.fn(), get: vi.fn(), resultsGet: vi.fn() }));
vi.mock("../../product/client", () => ({ productClient: { run: api } }));
const ref = { source: "queue-batch", id: "batch1" } as const;
const first = { ref, projectId: "one", status: "RUNNING", resultsSummary: [] };
const second = { ...first, ref: { ...ref, id: "batch2" } };
function deferred() {
  let resolve!: (value: unknown) => void;
  const promise = new Promise(r => { resolve = r; });
  return { promise, resolve };
}
const tick = (ms = 0) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const event = (kind: "status" | "result" | "progress" = "status", project = "one") =>
  act(() => invalidateRuns(project, { kind }));
beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  api.page.mockImplementation(({ cursor }) => Promise.resolve(cursor
    ? { items: [second], nextCursor: null }
    : { items: [first], nextCursor: "CURSOR" }));
});
afterEach(() => { cleanup(); vi.useRealTimers(); vi.restoreAllMocks(); vi.resetAllMocks(); });

it("merges activity notifications into one follow-up, ignores unrelated projects and progress", async () => {
  const initial = deferred();
  api.activitySummary.mockReturnValueOnce(initial.promise).mockResolvedValue({ items: [first], total: 1 });
  const { result, unmount } = renderHook(() => useRunActivity("one"));
  await tick(); expect(api.activitySummary).toHaveBeenCalledTimes(1);
  event(); event("result");
  await tick(50);
  await act(async () => initial.resolve({ items: [], total: 0 }));
  await tick(600);
  expect(result.current?.summary?.total).toBe(1);
  expect(api.activitySummary).toHaveBeenCalledTimes(2);
  event("status", "foreign"); event("progress");
  await tick(1000);
  expect(api.activitySummary).toHaveBeenCalledTimes(2);
  unmount(); await tick(40000);
  expect(api.activitySummary).toHaveBeenCalledTimes(2);
});

it.each([50, 300])("does not collapse history if appending takes %s ms with invalidation", async delay => {
  const { result } = renderHook(() => useRunReads("one", "all", ""));
  await tick();
  const next = deferred();
  api.page.mockReturnValueOnce(next.promise);
  event(); await tick(50);
  act(() => { void result.current.loadMore(); });
  await tick(delay);
  await act(async () => next.resolve({ items: [second], nextCursor: null }));
  await tick(200);
  expect(api.page.mock.calls.map(([p]) => p.cursor)).toEqual([null, "CURSOR"]);
  expect(result.current.page?.items).toHaveLength(2);
  expect(result.current.outdated).toBe(true);
  await act(async () => { await result.current.refreshList(); });
  expect(result.current.page?.items).toHaveLength(1);
  expect(result.current.outdated).toBe(false);
});

it("retries results after both detail recovery and a results error on a completed run", async () => {
  api.get.mockResolvedValueOnce(first).mockRejectedValueOnce(new Error("temporary detail failure"))
    .mockResolvedValue({ ...first, status: "SUCCEEDED", resultsSummary: ["new-asset"] });
  api.resultsGet.mockResolvedValueOnce([]).mockRejectedValueOnce(new Error("temporary results failure"))
    .mockResolvedValue([{ id: "new-asset" }]);
  const { result } = renderHook(() => useRunReads("one", "all", "", ref));
  await tick(); expect(api.resultsGet).toHaveBeenCalledTimes(1);
  event(); await tick(200); expect(result.current.detailError).toBeTruthy();
  event("result"); await tick(200);
  expect(result.current.detail?.status).toBe("SUCCEEDED");
  expect(result.current.resultsError).toBeTruthy();
  await tick(8500);
  expect(result.current.resultsError).toBeUndefined();
  expect(result.current.results).toEqual([{ id: "new-asset" }]);
  expect(api.resultsGet).toHaveBeenCalledTimes(3);
});
