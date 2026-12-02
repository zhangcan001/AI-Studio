// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { LAST_GENERATOR_SESSION_KEY } from "./types";
import { productRequest } from "./transport";
import { subscribeRunInvalidation } from "./runInvalidation";
import { onStoryEntitiesChanged, onGeneratorBindingsChanged } from "../services/appEvents";

const { invokeCommand } = vi.hoisted(() => ({ invokeCommand: vi.fn() }));
vi.mock("../services/ipc", () => ({ invokeCommand }));
const cleanup: Array<() => void> = [];
beforeEach(() => { vi.useFakeTimers(); invokeCommand.mockReset().mockResolvedValue(undefined); });
afterEach(() => { vi.runAllTimers(); cleanup.splice(0).forEach(stop => stop()); vi.useRealTimers(); });

it("publishes successful writes after the receipt, coalescing projections per project", async () => {
  const listener = vi.fn();
  cleanup.push(subscribeRunInvalidation(listener));
  const ref = { source: "queue-batch", id: "batch" } as const;
  await productRequest("product_run_cancel", { projectId: "a", runRef: ref });
  await productRequest("product_run_delete", { projectId: "a", runRef: ref });
  await productRequest("product_run_pause", { projectId: "b", runRef: ref });
  expect(listener).not.toHaveBeenCalled();
  vi.runAllTimers();
  expect(listener.mock.calls).toEqual([["a", { library: true }], ["b", { library: false }]]);
});

it("does not refresh for failed writes, read requests or cancelled imports", async () => {
  const listener = vi.fn(); cleanup.push(subscribeRunInvalidation(listener));
  invokeCommand.mockRejectedValueOnce(new Error("failed"));
  await expect(productRequest("product_creation_shot_delete", { projectId: "a", shotId: "s" })).rejects.toBeDefined();
  await productRequest("product_project_overview", { projectId: "a" });
  invokeCommand.mockResolvedValueOnce({ cancelled: true, imported: [], failed: [] });
  await productRequest("product_creation_assets_import", { projectId: "a", folder: false });
  vi.runAllTimers();
  expect(listener).not.toHaveBeenCalled();
});

it("routes nested project requests and preserves notifications after a later write fails", async () => {
  const listener = vi.fn(), entities = vi.fn(), generators = vi.fn();
  cleanup.push(subscribeRunInvalidation(listener), onStoryEntitiesChanged(entities), onGeneratorBindingsChanged(generators));
  await productRequest("product_story_entity_composition_usage_set", { request: { projectId: "a", shotId: "s", openingEntityId: null, endingEntityId: null } });
  invokeCommand.mockRejectedValueOnce(new Error("later failure"));
  await expect(productRequest("product_creation_shot_delete", { projectId: "a", shotId: "s" })).rejects.toBeDefined();
  vi.runAllTimers();
  expect(listener).toHaveBeenCalledWith("a", { library: false });
  expect(entities).toHaveBeenCalledWith({ projectId: "a" });
  expect(generators).not.toHaveBeenCalled();
});

it("binding changes clear the scoped remembered generator and notify subscribers", async () => {
  const changed = vi.fn(); cleanup.push(onGeneratorBindingsChanged(changed));
  sessionStorage.setItem(`${LAST_GENERATOR_SESSION_KEY}:a:video`, "old");
  sessionStorage.setItem(`${LAST_GENERATOR_SESSION_KEY}:b:video`, "keep");
  await productRequest("product_generator_binding_set", { projectId: "a", request: { stage: "video", mode: "REF2VA_IMAGE", selectionRef: "pair", expectedRevision: null, expectedBindingInstanceId: null } });
  vi.runAllTimers();
  expect(changed).toHaveBeenCalledWith({ projectId: "a" });
  expect(sessionStorage.getItem(`${LAST_GENERATOR_SESSION_KEY}:a:video`)).toBeNull();
  expect(sessionStorage.getItem(`${LAST_GENERATOR_SESSION_KEY}:b:video`)).toBe("keep");
  sessionStorage.clear();
});
