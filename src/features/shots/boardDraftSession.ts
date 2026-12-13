import type { BoardCommitRequest } from "../../product/types";

export interface BoardImage { assetId: string; name: string }
export interface BoardRow {
  key: string;
  checked: boolean;
  name: string;
  prompt: string;
  durationSeconds?: number;
  firstFrame?: BoardImage;
  lastFrame?: BoardImage;
  references: BoardImage[];
  revision?: number;
  committedShotId?: string;
}

export type BoardSubmission = {
  request: BoardCommitRequest;
  rows: ReadonlyMap<string, { revision: number; index: number }>;
  optionsRevision: number;
};

/** In-memory UI state. Only the operation ID is stored durably; no prompts or
 * assets are copied to WebView storage. One session is owned by one project. */
export function createBoardDraftSession(projectId: string, onDirtyChange?: (projectId: string, dirty: boolean) => void) {
  return {
    projectId, rows: [] as BoardRow[], optionsRevision: 0, onDirtyChange,
    pasteText: "", pasteLineMode: false, pastePrefix: "镜头",
    options: undefined as { selectionRef: string; presetId: string; defaultDuration: number } | undefined,
    pending: undefined as BoardSubmission | undefined,
  };
}
export type BoardDraftSession = ReturnType<typeof createBoardDraftSession>;

const sameImage = (a?: BoardImage, b?: BoardImage) => a?.assetId === b?.assetId && a?.name === b?.name;
function sameInput(a: BoardRow, b: BoardRow) {
  return a.name === b.name && a.prompt === b.prompt && a.durationSeconds === b.durationSeconds
    && sameImage(a.firstFrame, b.firstFrame) && sameImage(a.lastFrame, b.lastFrame)
    && a.references.length === b.references.length && a.references.every((image, i) => sameImage(image, b.references[i]));
}

export function recordBoardEdits(previous: BoardRow[], next: BoardRow[]): BoardRow[] {
  const prior = new Map(previous.map(row => [row.key, row]));
  return next.map(row => {
    const old = prior.get(row.key);
    if (!old || old === row || sameInput(old, row)) return row;
    return { ...row, revision: (old.revision ?? 0) + 1 };
  });
}
