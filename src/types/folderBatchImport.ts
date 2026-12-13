export type FolderImportMode = "text" | "firstLast" | "reference" | "image";
export interface FolderImportIssue { code: string; message: string; rowNumber?: number; shotId?: string }
export interface FolderImportRow {
  rowKey: string; selectionKey?: string; rowNumber: number; manifestId: string | null; mode: FolderImportMode; name: string;
  prompt: string; promptSections: import("./storyEntity").ShotPromptSections; referencePreview: string[]; referenceVideos?: string[]; referenceAudios?: string[]; seedPreview?: string | null;
  promptPreview: string; durationSeconds: number; width: number; height: number; generatorLabel: string;
  firstFrame: string | null; lastFrame: string | null; referenceCount: number; entityNames: string[]; openingComposition?: string | null; endingComposition?: string | null;
  /** Group of shots whose exact manifest generator cannot be used in this library. */
  rebindKey?: string;
  reboundSelectionRef?: string;
  errors: FolderImportIssue[]; warnings: FolderImportIssue[];
}
export interface FolderImportUnfinished {
  id: string; manifestSha256: string; stage: string; status: "writing" | "partial";
  shots: Array<{id: string; name: string}>;
  entities: Array<{id: string; name: string}>;
  assets: Array<{id: string; name: string}>;
  batch: {id: string; name: string} | null;
  unverifiedFiles: boolean;
}
export interface FolderImportPreview {
  sessionId: string; previewVersion: number; nameSuffix: string | null; displayRootName: string;
  manifestSha256: string; formatSource: "manifest" | "h3-batch" | "h3-omni-batch" | "folder-auto";
  autoDefaults?: FolderImportLegacyDefaults | null;
  shotCount: number; validCount: number; errorCount: number; warningCount: number; maxQueueItems: number; createQueueDefault: boolean;
  characters: Array<{ name: string; kind: string; action: "reuse" | "create"; imageCount: number; existingEntityId: string | null }>;
  rows: FolderImportRow[]; errors: FolderImportIssue[]; warnings: string[];
  unfinishedImports?: FolderImportUnfinished[];
}

export interface FolderImportCommitRequest {
 sessionId:string;previewVersion:number;manifestSha256:string;includeRowKeys:string[];
 createQueue:boolean;autoStart:boolean;nameSuffix:string|null;
}
export interface FolderImportResult {
 outcome:"completed"|"compensated"|"partial";
 failure:{stage:string;code:string;message:string}|null;
 compensationErrors:{target:string;id:string;message:string}[];
 createdRows:{rowKey:string;shotId:string;name:string}[];
 createdShotIds:string[];reusedEntityIds:string[];createdEntityIds:string[];importedAssetIds:string[];
 batchId:string|null;itemCount:number;autoStarted:boolean;autoQueued?:boolean;
 residual:{unverifiedFileCleanup:boolean;shotIds:string[];entityIds:string[];assetIds:string[];batchId:string|null};warnings:string[];
}

export interface FolderImportLegacyDefaults {selectionRef:string;durationSeconds:number;width:number;height:number}
export type FolderImportGeneratorRebindings = Record<string, string>;
export interface FolderImportPreviewOptions {nameSuffix:string|null;legacy?:FolderImportLegacyDefaults|null;generatorRebindings?:FolderImportGeneratorRebindings}
