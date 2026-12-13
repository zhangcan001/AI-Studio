// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { invalidateRuns } from "../../product/runInvalidation";
import { useRunActivity } from "./useRunActivity";

const run = vi.hoisted(() => ({ activitySummary: vi.fn() }));
vi.mock("../../product/client", () => ({ productClient: { run } }));
afterEach(() => { cleanup(); vi.restoreAllMocks(); run.activitySummary.mockReset(); });

it("shares in-flight activity across panels and ignores pure progress", async () => {
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  let deliver: (value: { total: number; items: never[]; primaryTaskId: null }) => void = () => {};
  run.activitySummary.mockImplementation(() => new Promise(resolve => { deliver = resolve; }));
  const header = renderHook(() => useRunActivity("one"));
  const card = renderHook(() => useRunActivity("one"));
  await waitFor(() => expect(run.activitySummary).toHaveBeenCalledTimes(1));
  await act(async () => deliver({ total: 200, items: [], primaryTaskId: null }));
  expect(header.result.current?.summary?.total).toBe(200);
  expect(card.result.current?.summary?.total).toBe(200);
  act(() => { invalidateRuns("one", { kind: "progress" }); invalidateRuns("different"); });
  await new Promise(resolve => setTimeout(resolve, 280));
  expect(run.activitySummary).toHaveBeenCalledTimes(1);
  act(() => invalidateRuns("one", { kind: "membership" }));
  await waitFor(() => expect(run.activitySummary).toHaveBeenCalledTimes(2));
});

it("ignores a previous project read and reports unknown, never zero, on failure", async () => {
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  let deliver: (value: { total: number; items: never[]; primaryTaskId: null }) => void = () => {};
  run.activitySummary.mockImplementation((id: string) => id === "one"
    ? new Promise(resolve => { deliver = resolve; })
    : Promise.reject(new Error("offline")));
  const panel = renderHook(({ id }) => useRunActivity(id), { initialProps: { id: "one" } });
  await waitFor(() => expect(run.activitySummary).toHaveBeenCalledWith("one"));
  panel.rerender({ id: "two" });
  await waitFor(() => expect(panel.result.current?.unavailable).toBe(true));
  await act(async () => deliver({ total: 7, items: [], primaryTaskId: null }));
  expect(panel.result.current).toEqual({ projectId: "two", unavailable: true });
});

