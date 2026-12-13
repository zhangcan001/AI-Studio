import { beforeEach, describe, expect, it } from "vitest";
import { creationProjectHasUnsavedDraft, storyboardDraftKeys, studioHasUnsavedDraft, useStudioStore } from "./studioStore";
import type { RecipeViewModel } from "../types/generation";

const mediaWorkflow: RecipeViewModel = {
  workflowId: "wfl_media",
  workflowVersionId: "wfv_media",
  recipeId: "rcp_media",
  name: "Media",
  category: "video",
  mode: "image_to_video",
  fields: [
    { key: "video", type: "video", label: "Video", required: true },
    { key: "audio", type: "audio", label: "Audio", required: false },
    { key: "videos", type: "videos", label: "Videos", required: false, minItems: 0, maxItems: 3 },
    { key: "audios", type: "audios", label: "Audios", required: false, minItems: 0, maxItems: 3 },
  ],
};

it("detects unsaved row drafts across pages and recipes using exact project/shot identity",()=>{
 const a=JSON.stringify(["p","a","recipe-one"]),b=JSON.stringify(["p","b","recipe-two"]),other=JSON.stringify(["p-other","a",null]);
 const state={storyboardPrompts:{[a]:"",[other]:"unrelated",broken:"ignored"},storyboardFields:{[b]:{duration:"8"}}};
 expect(storyboardDraftKeys(state,"p").sort()).toEqual([a,b].sort());
 expect(storyboardDraftKeys(state,"p","a")).toEqual([a]);
 expect(storyboardDraftKeys(state,"missing")).toEqual([]);
});

describe("studio media draft state", () => {
  beforeEach(() => {
    useStudioStore.getState().setSelectedWorkflow(undefined);
  });

  it("resets single and ordered media values with the selected workflow", () => {
    useStudioStore.getState().setSelectedWorkflow(mediaWorkflow);
    useStudioStore.getState().setValue("video", { type: "video_asset", assetId: "ast_video" });
    useStudioStore.getState().setValue("videos", { type: "video_assets", assetIds: ["ast_a", "ast_b"] });
    useStudioStore.getState().setSelectedWorkflow(mediaWorkflow);

    const values = useStudioStore.getState().values;
    expect(values.video).toBeUndefined();
    expect(values.audio).toBeUndefined();
    expect(values.videos).toEqual({ type: "video_assets", assetIds: [] });
    expect(values.audios).toEqual({ type: "audio_assets", assetIds: [] });
  });

  it("loads an asset-free project template draft without inventing media references", () => {
    const workflow: RecipeViewModel = {
      ...mediaWorkflow,
      fields: [
        { key: "prompt", type: "textarea", label: "提示词", required: true, default: "" },
        { key: "seed", type: "seed", label: "随机种子", defaultMode: "random" },
        { key: "video", type: "video", label: "参考视频", required: false },
      ],
    };
    useStudioStore.getState().loadDraft(workflow, {
      prompt: { type: "string", value: "人物海报" },
      seed: { type: "seed_fixed", value: "42" },
    });
    expect(useStudioStore.getState().values).toEqual({
      prompt: { type: "string", value: "人物海报" },
      seed: { type: "seed_fixed", value: "42" },
    });
    expect(useStudioStore.getState().values.video).toBeUndefined();
  });

  it("marks user edits so a preferred preset cannot overwrite an active draft", () => {
    useStudioStore.getState().loadDraft(mediaWorkflow, {});
    expect(useStudioStore.getState().draftDirty).toBe(false);
    useStudioStore.getState().setValue("note", { type: "string", value: "用户草稿" });
    expect(useStudioStore.getState().draftDirty).toBe(true);
    useStudioStore.getState().loadDraft(mediaWorkflow, {});
    expect(useStudioStore.getState().draftDirty).toBe(false);
  });
});

it("M2-2 snapshots typed provenance and never restores it from equal manual text",()=>{
 const store=useStudioStore.getState(); store.resetDraft();
 store.applyCreationPrompt({promptId:"p",promptVersionId:"v",text:"exact"});
 const saved=useStudioStore.getState();
 store.loadCreationDraft(saved.values,saved.draftDirty,saved.creationPromptProvenance);
 expect(useStudioStore.getState().creationPromptProvenance).toEqual({promptId:"p",promptVersionId:"v"});
 store.setValue("width",{type:"integer",value:1280});
 expect(useStudioStore.getState().creationPromptProvenance?.promptVersionId).toBe("v");
 store.setValue("prompt",{type:"string",value:"exact"});
 expect(useStudioStore.getState().creationPromptProvenance).toBeUndefined();
 store.applyCreationPrompt({promptId:"p",promptVersionId:"v",text:"exact"}); store.removeValue("prompt");
 expect(useStudioStore.getState().creationPromptProvenance).toBeUndefined(); store.resetDraft();
});

it("native close protection observes unsaved row prompts and fields independently of the creation draft", () => {
  useStudioStore.setState({draftDirty:false, storyboardPrompts:{}, storyboardFields:{}});
  const key = JSON.stringify(["p","row","recipe"]);
  useStudioStore.getState().setStoryboardPrompt(key, "unsaved row");
  expect(useStudioStore.getState().draftDirty).toBe(false);
  expect(studioHasUnsavedDraft(useStudioStore.getState())).toBe(true);
  useStudioStore.getState().setStoryboardPrompt(key, undefined);
  useStudioStore.getState().setStoryboardField(key,"duration","8");
  expect(studioHasUnsavedDraft(useStudioStore.getState())).toBe(true);
  useStudioStore.getState().setStoryboardField(key,"duration",undefined);
  expect(studioHasUnsavedDraft(useStudioStore.getState())).toBe(false);
});


it("R07 refuses late saves after newer edits and after leaving and returning to the same draft", () => {
  const store = useStudioStore.getState();
  store.resetDraft();
  const a = JSON.stringify(["a","s1","video"]);
  const b = JSON.stringify(["b","s1","video"]);
  const first = store.activateCreation(a);
  store.loadCreationDraft({prompt:{type:"string",value:""}}, true);
  const old = useStudioStore.getState().creationRevision;
  store.setValue("prompt",{type:"string",value:"new"});
  expect(store.saveCreationRevision(a,first,old)).toBe(false);
  store.parkCreation(a,first,"pair-a","input-a");
  expect(useStudioStore.getState().creationDrafts[a].values.prompt).toEqual({type:"string",value:"new"});
  const other = store.activateCreation(b);
  store.loadCreationDraft({prompt:{type:"string",value:"b"}}, true);
  store.parkCreation(b,other,"pair-b","input-b");
  const second = store.activateCreation(a);
  expect(second).toBeGreaterThan(first);
  expect(store.saveCreationRevision(a,first,useStudioStore.getState().creationRevision)).toBe(false);
  expect(useStudioStore.getState().creationDrafts[b].selection).toBe("pair-b");
});

it("R07 retains operation identity across visits and preserves unrelated projects on discard", () => {
  const store = useStudioStore.getState();
  store.resetDraft();
  const a = JSON.stringify(["a","s1","video"]);
  const b = JSON.stringify(["b","s1","video"]);
  const first = store.activateCreation(a);
  const token = store.creationAttempt(a,"same request");
  store.setStoryboardPrompt(JSON.stringify(["a","s1",null]),"");
  store.parkCreation(a,first,"pair-a",null);
  const other = store.activateCreation(b);
  store.loadCreationDraft({prompt:{type:"string",value:"unrelated"}},true);
  store.parkCreation(b,other,"pair-b",null);
  store.resetDraft("a");
  expect(useStudioStore.getState().creationDrafts[a]).toBeUndefined();
  expect(useStudioStore.getState().creationDrafts[b].dirty).toBe(true);
  expect(useStudioStore.getState().storyboardPrompts[JSON.stringify(["a","s1",null])]).toBe("");
  expect(store.creationAttempt(a,"same request")).toBe(token);
  expect(store.creationAttempt(a,"edited request")).not.toBe(token);
});

it("clears the parked copy of the exact acknowledged draft without clearing another shot or project", () => {
  const get = useStudioStore.getState;
  get().resetDraft();
  const [a, b, foreign] = [["p","s1"],["p","s2"],["q","s1"]].map(parts => JSON.stringify([...parts,"video"]));
  const open = (key: string) => {
    const visit = get().activateCreation(key);
    get().loadCreationDraft({}, false);
    return visit;
  };
  const make = (key: string) => {
    const visit = open(key);
    get().setValue("prompt", { type: "string", value: key });
    get().parkCreation(key, visit, "selection", null);
    return visit;
  };
  const old = make(a); make(b); make(foreign);
  const visit = open(a), restored = get().creationDrafts[a];
  get().loadCreationDraft(restored.values, restored.dirty);
  const revision = get().creationRevision;
  expect(get().saveCreationRevision(a, old, revision)).toBe(false);
  expect(get().saveCreationRevision(a, visit, revision)).toBe(true);
  expect(get().creationDrafts[a]).toBeUndefined();
  expect(get().creationDrafts[b].dirty).toBe(true);
  expect(get().creationDrafts[foreign].dirty).toBe(true);
  expect(creationProjectHasUnsavedDraft(get(), "p")).toBe(true);
  get().discardCreationProject("p");
  expect(creationProjectHasUnsavedDraft(get(), "p")).toBe(false);
  expect(studioHasUnsavedDraft(get())).toBe(true);
  get().resetDraft();
});
