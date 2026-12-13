import { create } from "zustand";
import type {
  DraftValue,
  GenerationValues,
  PendingStudioAssetIntent,
  RecipeViewModel,
  StudioReuseProvenance,
} from "../types/generation";

export interface StoryboardFieldDraft { name?: string; duration?: string; sections?: Partial<import("../types/storyEntity").ShotPromptSections> }
/** Exact scoped keys, never substring/prefix project matching. Empty prompt is a draft too. */
export function storyboardDraftKeys(state: Pick<StudioState,"storyboardPrompts"|"storyboardFields">, projectId: string, shotId?: string) {
  return [...new Set([...Object.keys(state.storyboardPrompts),...Object.keys(state.storyboardFields)])].filter(key=>{
    try { const scope:unknown=JSON.parse(key);return Array.isArray(scope)&&scope.length===3&&scope[0]===projectId&&(shotId===undefined||scope[1]===shotId); } catch {return false;}
  });
}
export type CreationDraftScope = readonly [projectId: string, shotId: string | null, stage: "image" | "video"];
export const creationDraftKey = (scope: CreationDraftScope) => JSON.stringify(scope);
export interface CreationDraftRecord {
  selection: string;
  values: GenerationValues;
  dirty: boolean;
  editRevision: number;
  savedRevision: number;
  inputRevision?: string | null;
  formalVersion?: string;
  provenance?: import("../product/types").CreationPromptProvenance;
}
type CreationReceipt = { runRef: import("../product/types").RunRef; accepted: import("../product/types").CreationAccepted };
function belongsToProject(key: string, projectId: string) {
  try {
    const scope = JSON.parse(key) as unknown;
    return Array.isArray(scope) && scope.length === 3 && scope[0] === projectId;
  } catch { return false; }
}

interface StudioState {
  // Active values are a compatibility view of the current draft. An inactive
  // record is moved here rather than copied to a second active store.
  activeCreationKey?: string;
  creationVisit: number;
  creationRevision: number;
  creationSavedRevision: number;
  creationDrafts: Record<string, CreationDraftRecord>;
  creationReceipts: Record<string, CreationReceipt>;
  creationAttempts: Record<string, Record<string, string>>;
  activateCreation: (key: string) => number;
  parkCreation: (key: string, visit: number, selection: string, inputRevision: string | null, formalVersion?: string) => void;
  saveCreationRevision: (key: string, visit: number, revision: number) => boolean;
  rememberCreationReceipt: (key: string, receipt: CreationReceipt) => void;
  creationAttempt: (key: string, fingerprint: string) => string;
  clearCreationAttempts: (key: string, fingerprint?: string) => void;
  discardCreationProject: (projectId: string) => void;

  // Board sessions survive navigation; only their dirty project IDs belong in the exit guard.
  boardDraftProjects: ReadonlySet<string>;
  setBoardDraftDirty: (projectId: string, dirty: boolean) => void;
  storyboardFields: Record<string, StoryboardFieldDraft>;
  setStoryboardField: <K extends keyof StoryboardFieldDraft>(key: string, field: K, value: StoryboardFieldDraft[K]) => void;
  reviewComments: Record<string,string>;
  setReviewComment: (key:string, value:string|undefined)=>void;
  storyboardPrompts: Record<string, string>;
  setStoryboardPrompt: (key: string, prompt: string | undefined) => void;
  creationLabReturn?: { scope: string; route?: Extract<import("../app/routes/types").AppRoute, {kind: "create"}>; selectionRef: string; runRef: import("../product/types").RunRef | null; accepted: import("../product/types").CreationAccepted | null };
  creationPromptProvenance?: import("../product/types").CreationPromptProvenance;
  applyCreationPrompt: (choice: import("../product/types").CreationPromptProvenance & {text: string}) => void;
  setCreationLabReturn: (intent: StudioState["creationLabReturn"]) => void;
  pendingLibraryIntent?: import("../product/libraryTypes").LibraryCreateIntent;
  setPendingLibraryIntent: (intent: StudioState["pendingLibraryIntent"]) => void;
  pendingRunIntent?: { projectId: string; selectionRef: string; stage: "image" | "video"; values: GenerationValues;
    // Run reuse is staged until guarded navigation succeeds. Missing target is
    // retained only for the existing workflow-lab handoff, not new Runs reuse.
    target?: { shotId: string | null; requestId: string; approved: boolean } };
  setPendingRunIntent: (intent: StudioState["pendingRunIntent"]) => void;
  selectedWorkflow?: RecipeViewModel;
  selectedModelVersionId?: string;
  selectedPromptVersionId?: string;
  values: GenerationValues;
  draftDirty: boolean;
  validationErrors: Record<string, string>;
  pendingAssetIntent?: PendingStudioAssetIntent;
  reuseProvenance?: StudioReuseProvenance;
  setSelectedWorkflow: (workflow?: RecipeViewModel) => void;
  loadDraft: (workflow: RecipeViewModel, values: GenerationValues, modelVersionId?: string, promptVersionId?: string) => void;
  loadCreationDraft: (values: GenerationValues, dirty?: boolean, provenance?: import("../product/types").CreationPromptProvenance) => void;
  clearPromptVersion: () => void;
  setPendingAssetIntent: (intent: PendingStudioAssetIntent) => void;
  clearPendingAssetIntent: () => void;
  setReuseProvenance: (provenance?: StudioReuseProvenance) => void;
  setValue: (key: string, value: DraftValue) => void;
  removeValue: (key: string) => void;
  setValidationErrors: (errors: Record<string, string>) => void;
  clearValidationErrors: () => void;
  resetDraft: (discardProjectId?: string) => void;
}

export function studioHasUnsavedDraft(state: Pick<StudioState, "draftDirty" | "storyboardPrompts" | "storyboardFields"> & Partial<Pick<StudioState,"creationDrafts" | "boardDraftProjects">>): boolean {
  return Boolean(state.boardDraftProjects?.size) || state.draftDirty || Object.values(state.creationDrafts ?? {}).some(draft => draft.dirty) || Object.keys(state.storyboardPrompts).length > 0 || Object.keys(state.storyboardFields).length > 0;
}

export function creationProjectHasUnsavedDraft(state: StudioState, projectId: string): boolean {
  return Boolean(state.activeCreationKey && belongsToProject(state.activeCreationKey, projectId) && state.draftDirty)
    || Object.entries(state.creationDrafts).some(([key, draft]) => draft.dirty && belongsToProject(key, projectId));
}

export const useStudioStore = create<StudioState>((set, get) => ({
  creationVisit: 0,
  creationRevision: 0,
  creationSavedRevision: 0,
  creationDrafts: {},
  creationReceipts: {},
  creationAttempts: {},
  activateCreation: key => {
    const visit = get().creationVisit + 1;
    set({ activeCreationKey: key, creationVisit: visit });
    return visit;
  },
  parkCreation: (key, visit, selection, inputRevision, formalVersion) => set(state => {
    if (state.activeCreationKey !== key || state.creationVisit !== visit) return state;
    const creationDrafts = { ...state.creationDrafts };
    // A clean form is a view of the current shot, not a second authority.
    // Attempts and receipts have independent lifetimes, even on a clean exit.
    if (!state.draftDirty) delete creationDrafts[key];
    else creationDrafts[key] = {
      selection, values: state.values, dirty: true, provenance: state.creationPromptProvenance,
      editRevision: state.creationRevision, savedRevision: state.creationSavedRevision, inputRevision, formalVersion,
    };
    return { activeCreationKey: undefined, creationDrafts };
  }),
  saveCreationRevision: (key, visit, revision) => {
    const state = get();
    if (state.activeCreationKey !== key || state.creationVisit !== visit || state.creationRevision !== revision) return false;
    const creationDrafts = { ...state.creationDrafts };
    delete creationDrafts[key];
    set({ creationDrafts, creationSavedRevision: revision, draftDirty: false });
    return true;
  },
  rememberCreationReceipt: (key, receipt) => set(state => ({
    creationReceipts: { ...state.creationReceipts, [key]: receipt },
  })),
  creationAttempt: (key, fingerprint) => {
    const state = get();
    const attempts = state.creationAttempts[key] ?? {};
    const existing = attempts[fingerprint];
    if (existing) return existing;
    const created = crypto.randomUUID();
    set({creationAttempts: {...state.creationAttempts,[key]:{...attempts,[fingerprint]:created}}});
    return created;
  },
  clearCreationAttempts: (key, fingerprint) => set(state => {
    const creationAttempts = { ...state.creationAttempts };
    if (fingerprint === undefined) delete creationAttempts[key];
    else if (creationAttempts[key]) {
      const bucket = {...creationAttempts[key]};
      delete bucket[fingerprint];
      if (Object.keys(bucket).length) creationAttempts[key]=bucket;
      else delete creationAttempts[key];
    }
    return { creationAttempts };
  }),
  discardCreationProject: projectId => set(state => {
    const remaining = Object.fromEntries(Object.entries(state.creationDrafts).filter(([key]) => !belongsToProject(key, projectId)));
    if (!state.activeCreationKey || !belongsToProject(state.activeCreationKey, projectId)) return { creationDrafts: remaining };
    return {
      creationDrafts: remaining, activeCreationKey: undefined, creationVisit: state.creationVisit + 1,
      creationRevision: state.creationRevision + 1, creationSavedRevision: state.creationRevision + 1,
      values: {}, draftDirty: false, creationPromptProvenance: undefined,
    };
  }),

  boardDraftProjects: new Set<string>(),
  setBoardDraftDirty: (projectId, dirty) => set(state => {
    if (state.boardDraftProjects.has(projectId) === dirty) return state;
    const boardDraftProjects = new Set(state.boardDraftProjects);
    if (dirty) boardDraftProjects.add(projectId);
    else boardDraftProjects.delete(projectId);
    return { boardDraftProjects };
  }),
  storyboardFields: {},
  setStoryboardField: (key,field,value)=>set(state=>{
    const storyboardFields={...state.storyboardFields}, next={...storyboardFields[key]};
    if(value===undefined)delete next[field];else Object.assign(next,{[field]:value});
    if(Object.keys(next).length)storyboardFields[key]=next;else delete storyboardFields[key];
    return {storyboardFields};
  }),
  reviewComments: {},
  setReviewComment:(key,value)=>set(state=>{const reviewComments={...state.reviewComments};if(value===undefined||value==='')delete reviewComments[key];else reviewComments[key]=value;return {reviewComments};}),
  storyboardPrompts: {},
  setStoryboardPrompt: (key, prompt) => set(state => {
    const storyboardPrompts = { ...state.storyboardPrompts };
    if (prompt === undefined) delete storyboardPrompts[key]; else storyboardPrompts[key] = prompt;
    return { storyboardPrompts };
  }),
  applyCreationPrompt: ({promptId, promptVersionId, text}) => set(state => ({values: {...state.values, prompt: {type: "string", value: text}}, draftDirty: true, creationRevision: state.creationRevision + 1, creationPromptProvenance: {promptId, promptVersionId}})),
  setCreationLabReturn: (creationLabReturn) => set({ creationLabReturn }),
  setPendingLibraryIntent: (pendingLibraryIntent) => set({ pendingLibraryIntent }),
  setPendingRunIntent: (pendingRunIntent) => set({ pendingRunIntent }),
  values: {},
  draftDirty: false,
  validationErrors: {},
  setSelectedWorkflow: (workflow) =>
    set({
      selectedWorkflow: workflow,
      selectedModelVersionId: undefined,
      selectedPromptVersionId: undefined,
      values: workflow ? defaultGenerationValues(workflow) : {},
      draftDirty: false,
      validationErrors: {},
      reuseProvenance: undefined,
    }),
  loadDraft: (workflow, values, selectedModelVersionId, selectedPromptVersionId) =>
    set({ selectedWorkflow: workflow, selectedModelVersionId, selectedPromptVersionId, values, draftDirty: false, validationErrors: {} }),
  loadCreationDraft: (values, draftDirty = false, creationPromptProvenance) => set({ selectedWorkflow: undefined, creationPromptProvenance,
    selectedModelVersionId: undefined, selectedPromptVersionId: undefined, values, draftDirty, validationErrors: {}, reuseProvenance: undefined }),
  clearPromptVersion: () => set({ selectedPromptVersionId: undefined }),
  setPendingAssetIntent: (pendingAssetIntent) => set({ pendingAssetIntent }),
  clearPendingAssetIntent: () => set({ pendingAssetIntent: undefined }),
  setReuseProvenance: (reuseProvenance) => set({ reuseProvenance }),
  setValue: (key, value) =>
    set((state) => ({ values: { ...state.values, [key]: value }, draftDirty: true, creationRevision: state.creationRevision + 1, ...(key === "prompt" ? {creationPromptProvenance: undefined} : {}) })),
  removeValue: (key) =>
    set((state) => {
      const values = { ...state.values };
      delete values[key];
      return { values, draftDirty: true, creationRevision: state.creationRevision + 1, ...(key === "prompt" ? {creationPromptProvenance: undefined} : {}) };
    }),
  setValidationErrors: (validationErrors) => set({ validationErrors }),
  clearValidationErrors: () => set({ validationErrors: {} }),
  resetDraft: discardProjectId =>
    set(state => ({
      activeCreationKey: undefined,
      creationVisit: state.creationVisit + 1,
      creationRevision: state.creationRevision + 1,
      creationSavedRevision: state.creationRevision + 1,
      creationDrafts: discardProjectId ? Object.fromEntries(Object.entries(state.creationDrafts).filter(([key]) => !belongsToProject(key, discardProjectId))) : {},
      // Confirmed or unresolved submissions are not an editable draft. A
      // project switch must not make their operation IDs disappear.
      creationReceipts: discardProjectId ? state.creationReceipts : {},
      creationAttempts: discardProjectId ? state.creationAttempts : {},
      selectedWorkflow: undefined,
      selectedModelVersionId: undefined,
      selectedPromptVersionId: undefined,
      values: {},
      draftDirty: false,
      validationErrors: {},
      pendingAssetIntent: undefined,
      pendingRunIntent: undefined,
      creationLabReturn: undefined,
      creationPromptProvenance: undefined,
      pendingLibraryIntent: undefined,
      reuseProvenance: undefined,
    })),
}));

export function defaultGenerationValues(workflow: Pick<RecipeViewModel, "fields">): GenerationValues {
  return Object.fromEntries(
    workflow.fields.map((field) => {
      switch (field.type) {
        case "textarea":
          return [field.key, { type: "string", value: field.default }];
        case "integer":
          return field.default === undefined
            ? [field.key, undefined]
            : [field.key, { type: "integer", value: field.default }];
        case "number":
          return field.default === undefined
            ? [field.key, undefined]
            : [field.key, { type: "number", value: field.default }];
        case "seed":
          return field.defaultMode === "fixed"
            ? [field.key, { type: "seed_fixed", value: field.defaultValue ?? "" }]
            : [field.key, { type: "seed_random" }];
        case "image":
          return [field.key, undefined];
        case "images":
          return [field.key, { type: "image_assets", assetIds: [] }];
        case "video":
        case "audio":
          return [field.key, undefined];
        case "videos":
          return [field.key, { type: "video_assets", assetIds: [] }];
        case "audios":
          return [field.key, { type: "audio_assets", assetIds: [] }];
      }
    }).filter((entry): entry is [string, DraftValue] => Boolean(entry && entry[1] !== undefined)),
  );
}
