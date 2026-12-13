import { useEffect, useMemo, useRef, useState } from "react";
import { productClient } from "../../product/client";
import { normalizeProductError } from "../../product/errors";
import { subscribeRunInvalidation, type RunInvalidationOptions } from "../../product/runInvalidation";
import type { ProductRun, RunListFilter, RunRef, RunResult, RunSummaryPage } from "../../product/types";
import { runKey } from "./runsModel";

type ListRead = { page?: RunSummaryPage; loading: boolean; outdated: boolean; error?: string };
type SelectedRead = {
  detail?: ProductRun; results: RunResult[]; detailLoading: boolean; resultsLoading: boolean;
  missing: boolean; detailError?: string; resultsError?: string;
};
const emptySelected = (): SelectedRead => ({ results: [], detailLoading: false, resultsLoading: false, missing: false });
const hasActivity = (page?: RunSummaryPage) =>
  Boolean(page?.items.some(item => ["QUEUED", "RUNNING", "PAUSED"].includes(item.status)));

function useRunPage(projectId: string, filter: RunListFilter, keyword: string) {
  const scope = useMemo(() => ({ projectId, filter, keyword }), [projectId, filter, keyword]);
  const [snapshot, setSnapshot] = useState<{ scope: typeof scope; value: ListRead }>();
  const commands = useRef<{ refresh: () => Promise<void>; more: () => Promise<void> } | undefined>(undefined);
  useEffect(() => {
    let alive = true, request = 0, pages = 0, running = false, dirtyDuringRead = false;
    let timer: ReturnType<typeof setTimeout>;
    let value: ListRead = { loading: true, outdated: false };
    const publish = () => { if (alive) setSnapshot({ scope, value }); };
    async function read(append: boolean) {
      const cursor = append ? value.page?.nextCursor : null;
      if (append && (!cursor || running || value.outdated)) return;
      // Preserve scheduled invalidations for an append. A manual first-page
      // read already covers the timer's work.
      if (!append) clearTimeout(timer);
      running = true; dirtyDuringRead = false;
      const token = ++request;
      value = { ...value, loading: true, error: undefined };
      publish();
      try {
        const next = await productClient.run.page({ ...scope, cursor });
        if (!alive || request !== token) return;
        if (next.items.some(item => item.projectId !== projectId)) {
          throw { code: "PROJECT_SCOPE_VIOLATION" };
        }
        const byRef = new Map((append ? value.page?.items ?? [] : []).map(item => [runKey(item.ref), item]));
        for (const item of next.items) byRef.set(runKey(item.ref), item);
        pages = append ? pages + 1 : 1;
        value = { page: { ...next, items: [...byRef.values()] }, loading: false, outdated: append && dirtyDuringRead };
      } catch (error) {
        if (!alive || request !== token) return;
        value = { ...value, loading: false, outdated: value.outdated || (append && dirtyDuringRead),
          error: normalizeProductError(error).message };
      } finally {
        if (alive && request === token) { running = false; publish(); if (dirtyDuringRead && !append) schedule(); }
      }
    }
    function schedule() {
      if (!alive) return;
      if (running) { dirtyDuringRead = true; return; }
      if (pages > 1) { value = { ...value, outdated: true }; publish(); return; }
      clearTimeout(timer);
      timer = setTimeout(() => {
        if (running || pages > 1) schedule();
        else void read(false);
      }, 180);
    }
    const unsubscribe = subscribeRunInvalidation((changed, options) => {
      if (changed === projectId && options?.kind !== "progress") schedule();
    });
    const poll = setInterval(() => {
      // Active or uncertain first page only; leave an intentionally opened
      // history range stable until explicitly refreshed.
      if (document.visibilityState !== "hidden" && pages <= 1 && (hasActivity(value.page) || value.error)) schedule();
    }, 8000);
    const onVisible = () => {
      if (document.visibilityState !== "hidden" && pages <= 1) schedule();
    };
    document.addEventListener("visibilitychange", onVisible);
    commands.current = { refresh: () => read(false), more: () => read(true) };
    // Small debounce only while typing. The initial unfiltered page needs no delay.
    if (keyword) timer = setTimeout(() => void read(false), 150);
    else void read(false);
    return () => {
      alive = false; commands.current = undefined; unsubscribe();
      clearTimeout(timer); clearInterval(poll);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [scope, projectId, keyword]);
  const current: ListRead = snapshot?.scope === scope ? snapshot.value : { loading: true, outdated: false };
  return {
    ...current,
    listError: current.error,
    refreshList: () => commands.current?.refresh(),
    loadMore: () => commands.current?.more(),
  };
}

function useRunSelection(projectId: string, source: RunRef["source"] | undefined, id: string | undefined) {
  const scope = useMemo(() => ({ projectId, source, id }), [projectId, source, id]);
  const [snapshot, setSnapshot] = useState<{ scope: typeof scope; value: SelectedRead }>();
  const commands = useRef<{ detail: () => Promise<void>; results: () => Promise<void>; both: () => Promise<void> } | undefined>(undefined);
  useEffect(() => {
    if (!source || !id) return;
    const runRef: RunRef = { source, id };
    let alive = true, detailRequest = 0, resultRequest = 0;
    let detailReading = false, outputsReading = false;
    let queuedDetail = false, queuedResult = false, timer: ReturnType<typeof setTimeout>;
    let pendingDetail = false, pendingResults = false;
    let wantedResults = 0, loadedResults = -1;
    let loadedVersion: string | undefined, readingVersion: string | undefined;
    let readingEpoch = -1;
    const versionOf = (detail: ProductRun) => JSON.stringify(detail.resultsSummary);
    const needsResults = (detail: ProductRun) =>
      loadedVersion !== versionOf(detail) || loadedResults !== wantedResults;
    let value = emptySelected();
    const publish = (next: Partial<SelectedRead>) => {
      if (!alive) return;
      value = { ...value, ...next };
      setSnapshot({ scope, value });
    };
    async function readResults() {
      if (!alive || !value.detail || value.missing) return;
      const version = versionOf(value.detail), epoch = wantedResults;
      if (outputsReading) {
        queuedResult = queuedResult || readingVersion !== version || readingEpoch !== epoch;
        return;
      }
      readingVersion = version; readingEpoch = epoch;
      outputsReading = true; queuedResult = false;
      const token = ++resultRequest;
      publish({ resultsLoading: true, resultsError: undefined });
      try {
        const results = await productClient.run.resultsGet(projectId, runRef);
        if (alive && resultRequest === token && !value.missing) {
          loadedVersion = version; loadedResults = epoch;
          publish({ results });
        }
      } catch (error) {
        if (alive && resultRequest === token && !value.missing) {
          loadedResults = -1;
          publish({ resultsError: normalizeProductError(error).message });
        }
      } finally {
        if (alive && resultRequest === token) {
          outputsReading = false;
          publish({ resultsLoading: false });
          if (queuedResult && !value.missing) void readResults();
        }
      }
    }
    async function readDetail() {
      if (detailReading) { queuedDetail = true; return; }
      detailReading = true; queuedDetail = false;
      const token = ++detailRequest;
      publish({ detailLoading: true, detailError: undefined });
      try {
        const detail = await productClient.run.get(projectId, runRef);
        if (!alive || detailRequest !== token) return;
        if (detail.projectId !== projectId || runKey(detail.ref) !== runKey(runRef)) {
          throw { code: "PROJECT_SCOPE_VIOLATION" };
        }
        publish({ detail, missing: false });
        if (needsResults(detail)) void readResults();
      } catch (error) {
        if (!alive || detailRequest !== token) return;
        const issue = normalizeProductError(error);
        const missing = ["RUN_NOT_FOUND", "PROJECT_SCOPE_VIOLATION"].includes(issue.code);
        wantedResults++;
        if (missing) {
          // A previously authorized result request must not publish after the
          // scope failed, even if a later read restores the same run.
          resultRequest++; outputsReading = false; queuedResult = false;
          loadedVersion = undefined; loadedResults = -1;
        }
        publish({
          detail: undefined, missing, detailError: missing ? undefined : issue.message,
          ...(missing ? { results: [], resultsError: undefined, resultsLoading: false } : {}),
        });
      } finally {
        if (alive && detailRequest === token) {
          detailReading = false;
          publish({ detailLoading: false });
          if (queuedDetail) void readDetail();
        }
      }
    }
    const schedule = (options?: RunInvalidationOptions) => {
      if (!alive || options?.kind === "progress") return;
      pendingDetail = pendingDetail || options?.kind !== "result";
      if (!options?.kind || options?.kind === "result") {
        pendingResults = true;
        wantedResults++;
      }
      clearTimeout(timer);
      timer = setTimeout(() => {
        const refreshDetail = pendingDetail || (pendingResults && !value.detail);
        const refreshResults = pendingResults;
        pendingDetail = pendingResults = false;
        if (refreshDetail) void readDetail();
        if (refreshResults && value.detail) void readResults();
      }, 180);
    };
    const unsubscribe = subscribeRunInvalidation((changed, options) => { if (changed === projectId) schedule(options); });
    const poll = setInterval(() => {
      if (document.visibilityState === "hidden") return;
      if (!value.detail || ["QUEUED","RUNNING","PAUSED"].includes(value.detail.status)) schedule({ kind: "status" });
      else if (needsResults(value.detail)) void readResults();
    }, 8000);
    const onVisible = () => { if (document.visibilityState !== "hidden") schedule({ kind: "status" }); };
    document.addEventListener("visibilitychange", onVisible);
    commands.current = {
      detail: () => readDetail(),
      results: async () => { wantedResults++; await readResults(); },
      both: async () => {
        wantedResults++;
        await Promise.all([readDetail(), readResults()]);
      },
    };
    void readDetail();
    return () => {
      alive = false; commands.current = undefined; unsubscribe();
      clearTimeout(timer); clearInterval(poll);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [scope, projectId, source, id]);
  return {
    ...(snapshot?.scope === scope ? snapshot.value : { ...emptySelected(), detailLoading: Boolean(id) }),
    refreshDetail: () => commands.current?.detail(),
    refreshResults: () => commands.current?.results(),
    refreshSelection: () => commands.current?.both(),
  };
}

export function useRunReads(projectId: string, filter: RunListFilter, keyword: string, run?: RunRef) {
  const list = useRunPage(projectId, filter, keyword);
  const selected = useRunSelection(projectId, run?.source, run?.id);
  return { ...list, ...selected, refresh: async () => { await Promise.all([list.refreshList(), selected.refreshSelection()]); } };
}

