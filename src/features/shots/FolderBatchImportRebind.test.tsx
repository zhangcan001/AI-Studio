// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { GeneratorOption } from "../../product/types";
import type { FolderImportPreview, FolderImportResult, FolderImportRow } from "../../types/folderBatchImport";
import { FolderBatchImportPanel } from "./FolderBatchImportPanel";

const api = vi.hoisted(() => ({ pick: vi.fn(), rescan: vi.fn(), discard: vi.fn(), commit: vi.fn(), unfinished: vi.fn(), list: vi.fn() }));
vi.mock("../../product/client", () => ({
  productClient: {
    creation: { generatorsList: api.list },
    folderImport: { pick: api.pick, rescan: api.rescan, discard: api.discard, commit: api.commit, unfinished: api.unfinished },
  },
}));
const oldGroup = "a".repeat(64);
const newGroup = "b".repeat(64);
const ref = "generator:v1:5b227766762d6c6f63616c222c227263702d6c6f63616c225d";
const eligible: GeneratorOption = {
  selectionRef: ref, name: "本机参考配方", version: "1.0", mode: "REF2VA",
  mediaKind: "video", availability: true, availabilityReason: null, recommended: false, fields: [],
};
function fixture(id = "s1", key = oldGroup, rebound = false): FolderImportPreview {
  const rows: FolderImportRow[] = [1, 2, 3].map(rowNumber => ({
    rowNumber, rowKey: `row-${rowNumber}`, selectionKey: `shot-${rowNumber}`, manifestId: `id-${rowNumber}`,
    name: `镜头 ${rowNumber}`, mode: rowNumber < 3 ? "reference" : "text",
    prompt: "Synthetic preview", promptPreview: "Synthetic preview",
    promptSections: {style:null, summary:null, soundscape:null, music:null},
    referencePreview: [], firstFrame:null, lastFrame:null, referenceCount:0, entityNames:[],
    durationSeconds: 5, width: 960, height: 544,
    generatorLabel: rowNumber === 3 ? "仍有效的原配方" : rebound ? eligible.name : "旧配方",
    ...(rowNumber < 3 ? {rebindKey:key, ...(rebound ? {reboundSelectionRef:ref} : {})} : {}),
    errors: !rebound && rowNumber < 3 ? [{code:"GENERATOR_UNAVAILABLE",message:"本库没有原配方"}] : [],
    warnings: [],
  }));
  return {
    sessionId:id, previewVersion:rebound ? 2 : 1, nameSuffix:null, displayRootName:`fixture-${id}`, manifestSha256:id,
    formatSource:"manifest", shotCount:3, validCount:rebound ? 3 : 1, errorCount:rebound ? 0 : 2,
    warningCount:0, maxQueueItems:100, createQueueDefault:true, rows, characters:[], errors:[], warnings:[],
  };
}
function complete(): FolderImportResult {
  return {
    outcome:"completed", failure:null, compensationErrors:[], createdRows:[], createdShotIds:[],
    reusedEntityIds:[], createdEntityIds:[], importedAssetIds:[], batchId:null, itemCount:0, autoStarted:false,
    residual:{unverifiedFileCleanup:false, assetIds:[], shotIds:[], entityIds:[], batchId:null}, warnings:[],
  };
}
function mount() { return render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()}/>); }
async function pick(id = "s1", first = true) {
  fireEvent.click(screen.getByRole("button", {name:first ? "选择文件夹" : "重新选择文件夹"}));
  await screen.findByText(`fixture-${id}`);
}
beforeEach(() => {
  vi.resetAllMocks();
  api.unfinished.mockResolvedValue([]);
  api.discard.mockResolvedValue(undefined);
  api.list.mockResolvedValue([eligible, {...eligible,name:"停用的参考配方",selectionRef:"disabled",availability:false},
    {...eligible,name:"有效但模式不符",selectionRef:"wrong-mode",mode:"T2V"}]);
  api.pick.mockResolvedValue(fixture());
  api.rescan.mockResolvedValue(fixture("s1",oldGroup,true));
  api.commit.mockResolvedValue(complete());
});
afterEach(cleanup);

describe("explicit replacement of a manifest generator in a different library", () => {
  it("groups affected shots, asks the backend before enabling them, and keeps production off", async () => {
    mount(); await pick();
    const select = screen.getByRole("combobox",{name:/混合参考配方 1（2 个镜头）/});
    await screen.findByRole("option",{name:/本机参考配方/});
    expect(screen.queryByRole("option",{name:/停用|模式不符/})).toBeNull();
    expect((select as HTMLSelectElement).value).toBe("");
    fireEvent.click(screen.getByRole("checkbox",{name:/导入后立即开始生产/}));
    fireEvent.change(select,{target:{value:ref}});
    expect(screen.getByRole("button",{name:"确认导入"})).toHaveProperty("disabled",true);
    expect(screen.getByRole("checkbox",{name:"导入 镜头 1"})).toHaveProperty("disabled",true);

    let resolve!: (p: FolderImportPreview) => void;
    api.rescan.mockReturnValueOnce(new Promise<FolderImportPreview>(r => { resolve = r; }));
    fireEvent.click(screen.getByRole("button",{name:"应用配方并重新校验"}));
    expect(api.rescan).toHaveBeenCalledExactlyOnceWith("s1",{nameSuffix:null,generatorRebindings:{[oldGroup]:ref}});
    expect(api.commit).not.toHaveBeenCalled();
    await act(async () => resolve(fixture("s1",oldGroup,true)));

    await screen.findByText("这组替换配方已通过校验。");
    expect(screen.getByRole("checkbox",{name:"导入 镜头 3"})).toHaveProperty("checked",true);
    expect(screen.getByRole("checkbox",{name:"导入 镜头 1"})).toHaveProperty("checked",false);
    fireEvent.click(screen.getByRole("button",{name:"勾选本次新通过镜头"}));
    fireEvent.click(screen.getByRole("button",{name:"确认导入"}));
    await waitFor(() => expect(api.commit).toHaveBeenCalledExactlyOnceWith({
      sessionId:"s1", previewVersion:2, manifestSha256:"s1", includeRowKeys:["row-1","row-2","row-3"],
      createQueue:true, autoStart:false, nameSuffix:null,
    }));
  });

  it("never carries a choice to another folder or sends an override without choosing", async () => {
    api.pick.mockResolvedValueOnce(fixture()).mockResolvedValueOnce(fixture("s2",newGroup));
    api.rescan.mockResolvedValueOnce(fixture("s2",newGroup));
    mount(); await pick();
    await screen.findByRole("option",{name:/本机参考配方/});
    fireEvent.change(screen.getByRole("combobox",{name:/混合参考配方/}),{target:{value:ref}});
    await pick("s2",false);
    expect((screen.getByRole("combobox",{name:/混合参考配方/}) as HTMLSelectElement).value).toBe("");
    fireEvent.click(screen.getByRole("button",{name:"重新校验"}));
    expect(api.rescan).toHaveBeenCalledExactlyOnceWith("s2",{nameSuffix:null});
  });

  it("keeps unavailable rows blocked when no compatible local option exists", async () => {
    api.list.mockResolvedValue([]);
    mount(); await pick();
    await screen.findByText(/没有同模式的可选配方/);
    expect(screen.getByRole("checkbox",{name:"导入 镜头 1"})).toHaveProperty("disabled",true);
    expect(screen.queryByRole("button",{name:"应用配方并重新校验"})).toBeNull();
    expect(api.rescan).not.toHaveBeenCalled();
  });
});
