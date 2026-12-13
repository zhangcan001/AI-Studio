import { useEffect, useState } from "react";
import { productClient } from "../../product/client";
import { subscribeRunInvalidation } from "../../product/runInvalidation";
import type { RunActivitySummary } from "../../product/types";

type Snapshot = { projectId: string; summary?: RunActivitySummary; unavailable: boolean };
type Listener = (snapshot: Snapshot) => void;
type Observer = { subscribe: (recipient: Listener) => () => void };
const observers = new Map<string, Observer>();

function observeActivity(projectId: string): Observer {
  const existing = observers.get(projectId);
  if (existing) return existing;

  const listeners = new Set<Listener>();
  let timer: number | undefined;
  let running = false;
  let queued = false;
  let alive = true;

  function schedule(delay: number) {
    window.clearTimeout(timer);
    if (alive && document.visibilityState !== "hidden") timer = window.setTimeout(load, delay);
  }

  async function load() {
    if (!alive || document.visibilityState === "hidden") return;
    if (running) { queued = true; return; }
    running = true;
    let polling = 8000;
    try {
      const summary = await productClient.run.activitySummary(projectId);
      if (!alive) return;
      if (summary.items.some(item => item.projectId !== projectId)) {
        throw new Error("Activity project mismatch");
      }
      polling = summary.total === 0 ? 30000 : 8000;
      listeners.forEach(listener => listener({ projectId, summary, unavailable: false }));
    } catch {
      if (alive) listeners.forEach(listener => listener({ projectId, unavailable: true }));
    } finally {
      running = false;
      const again = queued;
      queued = false;
      schedule(again ? 0 : polling);
    }
  }

  const unsubscribe = subscribeRunInvalidation((changed, options) => {
    if (changed !== projectId || options?.kind === "progress") return;
    if (running) { queued = true; return; }
    schedule(200);
  });
  const onVisibility = () => {
    if (document.visibilityState === "hidden") { window.clearTimeout(timer); return; }
    if (running) queued = true;
    else schedule(0);
  };
  document.addEventListener("visibilitychange", onVisibility);

  const observer = {
    subscribe(listener: Listener) {
      const wasEmpty = !listeners.size;
      listeners.add(listener);
      // If a new panel joins an in-flight read, it receives the same response.
      // Otherwise a new panel gets a fresh observation, not a persistent cache.
      if (wasEmpty || !running) schedule(0);
      return () => {
        listeners.delete(listener);
        if (listeners.size) return;
        alive = false;
        window.clearTimeout(timer);
        document.removeEventListener("visibilitychange", onVisibility);
        unsubscribe();
        observers.delete(projectId);
      };
    },
  };
  observers.set(projectId, observer);
  return observer;
}

export function useRunActivity(projectId: string | undefined) {
  const [snapshot, setSnapshot] = useState<Snapshot>();
  useEffect(() => {
    if (!projectId) return;
    return observeActivity(projectId).subscribe(setSnapshot);
  }, [projectId]);
  return snapshot?.projectId === projectId ? snapshot : undefined;
}

