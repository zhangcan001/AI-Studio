export type TaskStatus =
  | "CREATED"
  | "VALIDATING"
  | "PREPARING"
  | "QUEUED"
  | "RUNNING"
  | "CANCEL_REQUESTED"
  | "COLLECTING"
  | "SUCCEEDED"
  | "FAILED"
  | "CANCELLED";

export interface TaskProgress {
  mode: "indeterminate" | "node" | "step";
  current?: number;
  total?: number;
}

export interface TaskError {
  code: string;
  message: string;
}

export interface TaskView {
  id: string;
  projectId: string;
  status: TaskStatus;
  promptId?: string;
  queueNumber?: number;
  progress: TaskProgress;
  error?: TaskError;
  createdAt: string;
  queuedAt?: string;
  startedAt?: string;
  finishedAt?: string;
  outputAssetIds: string[];
}

export interface RecoveryReport {
  examined: number;
  succeeded: number;
  failed: number;
  deferred: number;
  unresolved: number;
}

export type StartupTaskRecovery =
  | { phase: "running" }
  | { phase: "complete"; report: RecoveryReport }
  | { phase: "failed"; report: RecoveryReport | null };
