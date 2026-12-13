export const GENERATOR_BINDINGS_CHANGED = "ai-studio:generator-bindings-changed";
export const LAST_GENERATOR_SESSION_KEY = "aistudio.create.lastGenerator.v1";

export interface RunRef { source: "production-run" | "queue-batch" | "task"; id: string }
export interface GeneratorCapabilities {
  durationSeconds: { min: number | null; max: number | null; step: number | null } | null;
  firstFrame: boolean;
  lastFrame: boolean;
  mediaSlots: { key: string; kind: "image" | "video" | "audio"; min: number; max: number; ordered: boolean }[];
  requiredKeys: string[];
}

export interface GeneratorOption {
  selectionSource?: "explicit" | "shot" | "projectDefault" | "projectMode" | "catalog";
  needsConfirmation?: boolean;
  capabilities?: GeneratorCapabilities;
  selectionRef: string;
  name: string;
  version: string;
  mode: string;
  mediaKind: "image" | "video";
  availability: boolean;
  availabilityReason: string | null;
  recommended: boolean;
  fields: import("../types/generation").RecipeField[];
  persistentInputs?: boolean;
  resolutionPresets?: { id: string; label: string; width: number; height: number }[];
}
export interface GeneratorBindingSummary {
  stage: string;
  mode: string;
  selectionRef: string;
  revision: number;
  bindingInstanceId: string;
}
export interface GeneratorBindingSetRequest {
  stage: string;
  mode: string;
  selectionRef: string;
  expectedRevision: number | null;
  expectedBindingInstanceId: string | null;
}
export interface ProjectOverview {
  generatorBindings?: GeneratorBindingSummary[];
  blockingState: "HEALTHY" | "WARNING" | "BLOCKED";
  project: { id: string; name: string; description: string | null; createdAt: string; updatedAt: string };
  progress: { total: number; completed: number; failed: number };
  nextAction: { kind: string; priority: number; reasonCode: string; reason: string; shotId: string | null; batchId: string | null; taskId: string | null; assetId: string | null };
  blockingIssues: { severity: string; title: string }[];
  activeRuns: { runningBatches: number; pausedBatches: number; activeTasks: number };
  recentResults: { total: number; images: number; videos: number };
  runtimeReadiness: { status: "READY" | "WARNING" | "BLOCKED" | null; connection: string | null; workflowReady: number; workflowTotal: number; runtimeBusy: boolean; activeTaskCount: number; productionBusy: boolean };
}
export interface ProductRun {
  ref: RunRef;
  projectId: string;
  title: string;
  status: "QUEUED" | "RUNNING" | "PAUSED" | "FAILED" | "SUCCEEDED" | "PARTIAL" | "CANCELLED";
  phase: string;
  createdAt: string;
  updatedAt: string;
  progress: { total: number; succeeded: number; failed: number; cancelled: number };
  recoverability: { retryItemIds: string[]; reviewRequired: number };
  resultsSummary: string[];
  errorSummary: string | null;
  preferredParent: RunRef | null;
  availableActions: string[];
  detail?: { sources: RunShotContext[]; inputs: RunInput[] };
}
export interface RunRetryRequest { ref: RunRef; selectedItemIds: string[] }

export interface CreationShotSummary { id: string; name: string; ordinal: number }
export interface CreationShot {
  summary: CreationShotSummary;
  prompt: string;
  selectionRef: string | null;
  values: Record<string, import("../types/generation").DraftValue>;
  referenceAssetIds: string[];
  selectedResultId: string | null;
  recentRun: RunRef | null;
}
export interface CreationAsset { reviewState?: string|null; id: string; name: string; mediaKind: "image" | "video" | "audio"; selected: boolean; thumbnailBytes?: number[] | null }
export interface CreationContext {
  projectId: string;
  projectName: string;
  stage: "image" | "video";
  shots: CreationShotSummary[];
  selectedShot: CreationShot | null;
  candidates: CreationAsset[];
  mediaInputs: CreationAsset[];
  promptChoices: CreationPromptChoice[];
}
export interface CreationWorkbenchShot { shot: CreationShot; candidates: CreationAsset[]; taskStatus?: string|null }
export interface CreationWorkbench {
  projectId: string;
  projectName: string;
  stage: "image" | "video";
  shots: CreationShotSummary[];
  items: CreationWorkbenchShot[];
  overview?: CreationWorkbenchShot[];
  truncated: number;
}
export interface CreationPromptChoice { promptId: string; promptVersionId: string; name: string; version: number; text: string }
export interface CreationPromptProvenance { promptId: string; promptVersionId: string }
/** Name edit; optional inline row fields persist the stage prompt and generator scalar values. */
export interface CreationShotUpdate { shotId: string; name: string; stage?: "image" | "video"; prompt?: string; selectionRef?: string; values?: Record<string, import("../types/generation").DraftValue> }
export interface CreationSubmission {
  expectedVideoInputs?: import("../types/shotVideoInput").VideoInputToken | null;
  promptId?: string;
  promptVersionId?: string;
  projectId: string;
  shotId: string;
  stage: "image" | "video";
  selectionRef: string;
  values: Record<string, import("../types/generation").DraftValue>;
  submissionIdempotencyKey: string;
}
export interface CreationReadiness {
  ready: boolean;
  issues: { code: import("./errors").ProductErrorCode; message: string; details: import("./errors").ProductErrorDetails }[];
  fieldErrors: CreationReadiness["issues"];
  actions: string[];
}
export interface CreationAccepted {
  accepted: boolean;
  runRef: RunRef;
  startOutcome: "STARTED" | "QUEUED" | "FAILED_TO_START" | "ALREADY_ACCEPTED";
  startIssue: CreationReadiness["issues"][number] | null;
}

export interface BoardCommitRequest {
  projectId: string;
  operationId: string;
  selectionRef: string;
  rows: { name: string; prompt: string; values: import("../types/generation").GenerationValues; inputs: import("../types/shotVideoInput").VideoInputAsset[] }[];
}
export interface BoardReceipt {
  version: 1;
  projectId: string;
  operationId: string;
  shotIds: string[];
}
export interface BoardReceiptPage { items: BoardReceipt[]; nextCursor: string | null }

export type RunListFilter = "all" | "active" | "failed" | "completed";
export interface RunList { items: ProductRun[]; nextCursor: string | null; coverage: string }
export interface RunShotContext { id: string; name: string; stage: string }
export interface RunInput { executionStatus?: string; taskId: string | null; itemId?: string | null; shotId?: string | null; shotName?: string | null; generatorName: string; selectionRef: string | null; values: Record<string, import("../types/generation").DraftValue>; reuseUnavailableReason: string | null; errorMessage: string | null }
export interface RunResult { assetId: string; name: string; mediaKind: string | null; assetExists: boolean; availability: string | null; reviewState: string | null; reviewRevision: number | null; sourceShotIds: string[]; selectedShotIds: string[]; thumbnailBytes: number[] | null }
export interface RunResultReviewRequest { runRef: RunRef; assetId: string; decision: "APPROVED" | "REJECTED"; comment: string; expectedRevision: number }

export type CreationShotRowSave = { shotId: string; stage: "video"; prompt?: string; selectionRef?: string; values?: Record<string, Extract<import("../types/generation").DraftValue, { type: "string" | "integer" | "number" | "seed_random" | "seed_fixed" }>>; entityIds?: string[] };
export type CreationShotRowSaveResult = { shot: CreationShot; boundEntities: import("../types/storyEntity").StoryEntity[] };

export interface SelectedVideoExport {exported:number;failed:number;directory:string;entries:{ordinal:number;shotId:string;shotName:string;assetId:string;fileName:string|null;error:string|null}[];manifestError:string|null;openError:string|null;mergedVideo?:string|null;mergedError?:string|null;edlFile?:string|null;fcpxmlFile?:string|null;timelineError?:string|null}

/** Lightweight display, never a source of execution/retry permission. */
export interface RunSummary {
  ref: RunRef;
  projectId: string;
  title: string;
  status: ProductRun["status"];
  startDisposition: "ready" | "waiting" | "blocked" | null;
  updatedAt: string;
  progress: ProductRun["progress"];
  resultCount: number;
  errorSummary: string | null;
  integrity: "ok" | "review";
}

export interface RunPageRequest {
  projectId: string;
  filter?: RunListFilter;
  keyword?: string | null;
  cursor?: string | null;
  limit?: number;
}

export interface RunSummaryPage {
  items: RunSummary[];
  nextCursor: string | null;
  coverage: string;
}

export interface ShotRunState {
  shotId: string;
  runRef: RunRef | null;
  taskId: string | null;
  state: ProductRun["status"] | "UNKNOWN" | null;
  startBlocked?: boolean;
  resultRevision: string;
  title: string;
  progress: ProductRun["progress"];
}
export interface ShotRunStates {
  projectId: string;
  items: ShotRunState[];
  unlocatedActiveCount: number;
}

export interface RunActivitySummary {
  total: number;
  items: RunSummary[];
  primaryTaskId: string | null;
}
