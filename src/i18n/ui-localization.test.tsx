import { describe, expect, it } from "vitest";

const keyUiSources = import.meta.glob([
  "../app/v3/AppShellV3.tsx",
  "../app/v3/ShellChrome.tsx",
  "../app/v3/ProjectOverviewPage.tsx",
  "../features/create/CreatePage.tsx",
  "../features/create/StoryboardWorkbench.tsx",
  "../features/runs/RunsPage.tsx",
  "../features/runs/RunDetail.tsx",
  "../features/library/LibraryPage.tsx",
  "../features/library/LibraryDetail.tsx",
  "../features/generators/GeneratorSettingsPage.tsx",
  "../features/settings/SettingsWorkspace.tsx",
  "../features/projects/ProjectWorkspace.tsx",
  "../features/tasks/TaskHistory.tsx",
  "../features/production/ProductionAuditCenter.tsx",
  "../features/assets/AssetPreview.tsx",
  "../features/shots/ShotBulkConfigPanel.tsx",
], { query: "?raw", import: "default", eager: true }) as Record<string, string>;

const forbiddenVisibleCopy = [
  "PROJECT STRUCTURE",
  "CREATION CONTEXT",
  "GENERATE",
  "INSPECTOR",
  "RUNTIME",
  "CANDIDATE",
  "SETTINGS",
  "PROMPT PREVIEW",
  "PRODUCTION QUEUE",
  "WORKFLOW / RECIPE",
  "RUN IMAGES",
  "RUN VIDEO",
  "RETRY H3",
  "Production Run",
  "Prompt Library",
  "Asset Library",
  "Episode Production",
  "Scene Production",
  "Series Production",
  "MiniMax",
  "Kera2",
  "Turbo",
  "READY 批次",
  "label: \"Project\"",
  "label: \"Anchor\"",
  "label: \"Custom\"",
  ">Python<",
  "READY ·",
  "WARNING ·",
  "BLOCKED ·",
  "WORKFLOW_UNAVAILABLE",
];

function readKeyUi(): string {
  return Object.values(keyUiSources).join("\n");
}

describe("AI Studio 中文界面守卫", () => {
  it("关键页面不重新出现普通英文界面文案", () => {
    const source = readKeyUi();
    const findings = forbiddenVisibleCopy.filter((copy) => copy === "GENERATE"
      ? /(?<![A-Z])GENERATE(?![A-Z])/.test(source)
      : source.includes(copy));
    expect(findings).toEqual([]);
  });

  it("保留中文导航和生产入口文案", () => {
    const source = readKeyUi();
    expect(source).toContain("创作");
    expect(source).toContain("生产队列");
    expect(source).toContain("提示词");
    expect(source).toContain("素材库");
    expect(source).toContain("运行环境");
  });
});
