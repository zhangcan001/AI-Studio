import { GENERATOR_BINDINGS_CHANGED } from "../product/types";
import type { DesktopPreferences } from "../types/settings";
import { STORY_ENTITIES_CHANGED } from "../types/storyEntity";

export type AppToastTone = "info" | "success" | "warning" | "error";

export interface AppToastPayload {
  message: string;
  tone?: AppToastTone;
}

export interface ProjectScopedEventPayload {
  projectId?: string;
}

export interface AppEventMap {
  "ai-studio:toast": AppToastPayload;
  "ai-studio:desktop-prefs-changed": DesktopPreferences;
  [GENERATOR_BINDINGS_CHANGED]: ProjectScopedEventPayload;
  [STORY_ENTITIES_CHANGED]: ProjectScopedEventPayload;
}

export function emitAppEvent<K extends keyof AppEventMap>(name: K, detail: AppEventMap[K]): void {
  if (typeof window === "undefined") return;
  window.dispatchEvent(new CustomEvent<AppEventMap[K]>(name, { detail }));
}

export function onAppEvent<K extends keyof AppEventMap>(
  name: K,
  handler: (detail: AppEventMap[K]) => void,
): () => void {
  if (typeof window === "undefined") return () => {};
  const listener = (event: Event) => {
    const detail = (event as CustomEvent<AppEventMap[K] | undefined>).detail;
    if (detail !== undefined) handler(detail);
  };
  window.addEventListener(name, listener);
  return () => window.removeEventListener(name, listener);
}

export function emitToast(message: string, tone: AppToastTone = "info"): void {
  emitAppEvent("ai-studio:toast", { message, tone });
}

export function emitGeneratorBindingsChanged(projectId: string): void {
  emitAppEvent(GENERATOR_BINDINGS_CHANGED, { projectId });
}

export function onGeneratorBindingsChanged(
  handler: (detail: ProjectScopedEventPayload) => void,
): () => void {
  if (typeof window === "undefined") return () => {};
  const listener = (event: Event) => {
    const detail = (event as CustomEvent<ProjectScopedEventPayload | undefined>).detail ?? {};
    handler(detail);
  };
  window.addEventListener(GENERATOR_BINDINGS_CHANGED, listener);
  return () => window.removeEventListener(GENERATOR_BINDINGS_CHANGED, listener);
}

export function emitStoryEntitiesChanged(projectId?: string): void {
  emitAppEvent(STORY_ENTITIES_CHANGED, projectId ? { projectId } : {});
}

export function onStoryEntitiesChanged(
  handler: (detail: ProjectScopedEventPayload) => void,
): () => void {
  if (typeof window === "undefined") return () => {};
  const listener = (event: Event) => {
    const detail = (event as CustomEvent<ProjectScopedEventPayload | undefined>).detail ?? {};
    handler(detail);
  };
  window.addEventListener(STORY_ENTITIES_CHANGED, listener);
  return () => window.removeEventListener(STORY_ENTITIES_CHANGED, listener);
}
