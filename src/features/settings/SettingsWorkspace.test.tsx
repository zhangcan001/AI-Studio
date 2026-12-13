// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { SettingsWorkspace } from "./SettingsWorkspace";
import type { ComfyPreflightReport } from "../../types/settings";
const api = vi.hoisted(() => ({ getComfySettings: vi.fn(), getStorageSummary: vi.fn(), cancelPendingDataRootMigration: vi.fn(), resetDataRoot: vi.fn(), cleanupRejectedVideos: vi.fn(), listComfyEnvironmentProfiles: vi.fn(), testComfyConnection: vi.fn(), testComfyEnvironmentProfile: vi.fn(), saveComfyEndpoint: vi.fn(), applyComfyEnvironmentProfile: vi.fn(), getComfyPreflight: vi.fn(), summary: vi.fn() }));
vi.mock("../../services/tauriClient", async () => ({ ...await vi.importActual<typeof import("../../services/tauriClient")>("../../services/tauriClient"), ...api }));
vi.mock("../../services/diagnosticsClient", () => ({ diagnosticsClient: { summary: api.summary } }));
vi.mock("./DiagnosticsExecutionPanel", () => ({ DiagnosticsExecutionPanel: () => <section aria-label="执行诊断">任务诊断与执行遥测</section> }));
vi.mock("./RepairJobsStatusSection", () => ({ RepairJobsStatusSection: () => <section aria-label="修复任务">修复任务状态</section> }));
const applied = { schemaVersion: 1, endpoint: "http://127.0.0.1:8188" };
const profile = { id: "owned-profile", name: "测试环境", endpoint: "http://127.0.0.1:9999", createdAt: "", updatedAt: "" };
const report: ComfyPreflightReport = { endpoint: applied.endpoint, status: "READY", checkedAt: "", connection: "CONNECTED", runtimeBusy: false, activeTaskCount: 0, productionBusy: false, workflowSummary: { workflowReady: 5, workflowTotal: 5, workflowBlocked: 0 }, issues: [] };
beforeEach(() => {
  vi.resetAllMocks(); api.getComfySettings.mockResolvedValue(applied); api.listComfyEnvironmentProfiles.mockResolvedValue([profile]);
  api.getStorageSummary.mockRejectedValue(new Error("outside tauri"));
  api.summary.mockResolvedValue({ appVersion: "2.0.0-personal", platform: "windows", architecture: "x64", runMode: "test", databaseHealthy: true, comfyStatus: "CONNECTED", workflowPackages: 5, validWorkflowPackages: 5, invalidWorkflowPackages: 0, activeTaskCount: 0, productionBusy: false, loggingAvailable: true, logRetentionDays: 7 });
  api.testComfyConnection.mockResolvedValue({ connected: true, endpoint: profile.endpoint, version: "fixture", gpu: [], nodeCount: 5 });
  api.testComfyEnvironmentProfile.mockResolvedValue({ connected: true, endpoint: profile.endpoint, version: "fixture", gpu: [], nodeCount: 5 });
  api.saveComfyEndpoint.mockImplementation(async endpoint => ({ ...applied, endpoint }));
  api.applyComfyEnvironmentProfile.mockResolvedValue({ ...applied, endpoint: profile.endpoint }); api.getComfyPreflight.mockResolvedValue(report);
});
afterEach(cleanup);
async function page(props: Partial<Parameters<typeof SettingsWorkspace>[0]> = {}) {
  const callbacks = { onEndpointApplied: vi.fn(), onOpenProjectGenerators: vi.fn(), onOpenToolHub: vi.fn() };
  render(<SettingsWorkspace connectionLoading={false} capabilityLoading={false} onReconnect={vi.fn()} onRefreshCapabilities={vi.fn()} {...callbacks} {...props} />);
  await waitFor(() => expect((screen.getByLabelText("ComfyUI 地址") as HTMLInputElement).value).toBe(applied.endpoint));
  return callbacks;
}
it("orders runtime setup/configuration/preflight ahead of summary and deep diagnostics without deleting them", async () => {
  await page(); const ids = [...document.querySelectorAll("h3,h4")].map(n => n.textContent);
  expect(ids.indexOf("运行环境准备")).toBeLessThan(ids.indexOf("ComfyUI 运行环境"));
  expect(screen.getByRole("link", { name: "配置并应用 ComfyUI 地址" }).getAttribute("href")).toBe("#comfy-endpoint");
  expect(screen.getByRole("link", { name: "执行运行预检" }).getAttribute("href")).toBe("#settings-preflight-title");
  expect(ids.indexOf("ComfyUI 运行环境")).toBeLessThan(ids.indexOf("运行预检"));
  expect(ids.indexOf("运行预检")).toBeLessThan(ids.indexOf("应用信息与隐私"));
  const preflight = screen.getByRole("region", { name: "运行预检" });
  expect(preflight.compareDocumentPosition(screen.getByRole("region", { name: "执行诊断" })) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(screen.getByRole("region", { name: "修复任务" })).toBeTruthy(); expect(screen.getByRole("button", { name: "导出诊断包" })).toBeTruthy();
});
it("tests only the draft endpoint, explains unapplied state and never saves/applies it", async () => {
  const cb = await page(); fireEvent.change(screen.getByLabelText("ComfyUI 地址"), { target: { value: profile.endpoint } });
  expect(screen.getByText("尚未应用")).toBeTruthy(); expect(screen.getByText(/测试连接仅测试.*不会保存或应用/)).toBeTruthy(); expect(screen.getByText(/当前输入只用于测试/)).toBeTruthy();
  fireEvent.click(within(screen.getByLabelText("ComfyUI 地址").closest(".settings-endpoint-form") as HTMLElement).getByRole("button", { name: "测试连接" }));
  await screen.findByText(/已连接：fixture/);
  expect(api.testComfyConnection).toHaveBeenCalledWith(profile.endpoint);
  expect(api.saveComfyEndpoint).not.toHaveBeenCalled(); expect(api.applyComfyEnvironmentProfile).not.toHaveBeenCalled(); expect(cb.onEndpointApplied).not.toHaveBeenCalled();
});
it("explicit save/apply uses existing service, updates applied endpoint and clears test result", async () => {
  const cb = await page(); fireEvent.change(screen.getByLabelText("ComfyUI 地址"), { target: { value: profile.endpoint } });
  fireEvent.click(within(screen.getByLabelText("ComfyUI 地址").closest(".settings-endpoint-form") as HTMLElement).getByRole("button", { name: "测试连接" })); await screen.findByText(/已连接：fixture/);
  fireEvent.click(screen.getByRole("button", { name: "保存并应用" })); await screen.findByText("ComfyUI 地址已保存并应用。");
  expect(api.saveComfyEndpoint).toHaveBeenCalledWith(profile.endpoint); expect(cb.onEndpointApplied).toHaveBeenCalledTimes(1);
  expect(screen.queryByText("尚未应用")).toBeNull(); expect(screen.queryByText(/已连接：fixture/)).toBeNull();
  expect((screen.getByLabelText("ComfyUI 地址") as HTMLInputElement).value).toBe(profile.endpoint);
});
it("profile test rereads connection without switching current environment", async () => {
  const cb = await page(); const card = within(await screen.findByRole("article", { name: "ComfyUI 环境 测试环境" }));
  fireEvent.click(card.getByRole("button", { name: "测试" })); await card.findByText(/已连接 · ComfyUI fixture/);
  expect(api.testComfyEnvironmentProfile).toHaveBeenCalledWith(profile.id); expect(api.testComfyConnection).not.toHaveBeenCalled(); expect(api.applyComfyEnvironmentProfile).not.toHaveBeenCalled(); expect(api.saveComfyEndpoint).not.toHaveBeenCalled(); expect(cb.onEndpointApplied).not.toHaveBeenCalled();
  expect((screen.getByLabelText("ComfyUI 地址") as HTMLInputElement).value).toBe(applied.endpoint);
});
it("profile apply invokes real apply contract and updates current label before existing preflight", async () => {
  const cb = await page(); const card = within(await screen.findByRole("article", { name: "ComfyUI 环境 测试环境" }));
  fireEvent.click(card.getByRole("button", { name: "应用" })); await screen.findByText("已切换到 测试环境。");
  expect(api.applyComfyEnvironmentProfile).toHaveBeenCalledWith(profile.id); expect(cb.onEndpointApplied).toHaveBeenCalledTimes(1);
  expect(card.getByText("当前环境")).toBeTruthy(); expect(api.getComfyPreflight).toHaveBeenCalledTimes(1);
});
it("explains readonly preflight without guaranteeing real generation", async () => {
  await page(); expect(screen.getByText(/只读检查当前已应用环境.*不会切换环境、启动生成或修改工作流与模型/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "立即预检" })); await screen.findByText(/当前已知依赖可用/);
  expect(api.getComfyPreflight).toHaveBeenCalledWith(); expect(api.saveComfyEndpoint).not.toHaveBeenCalled();
  expect(screen.getByText(/预检不保证真实生成成功/)).toBeTruthy();
});
it("offers exact current-project generator callback, separate from global runtime", async () => {
  const cb = await page({ projectId: "project-owned" }); fireEvent.click(screen.getByRole("button", { name: "检查当前项目生成器" }));
  expect(cb.onOpenProjectGenerators).toHaveBeenCalledWith("project-owned"); expect(api.saveComfyEndpoint).not.toHaveBeenCalled();
  expect(screen.getByText(/保存地址不会自动绑定生成器/)).toBeTruthy();
});
it("shows explanation rather than a dead generator button without a project", async () => {
  await page(); expect(screen.queryByRole("button", { name: "检查当前项目生成器" })).toBeNull(); expect(screen.getByText(/选择项目后/)).toBeTruthy();
});
it("does not expose retired Tool Hub entry in settings", async () => {
  await page();
  expect(screen.queryByRole("button", { name: "查看本地工具登记（高级）" })).toBeNull();
  expect(api.testComfyConnection).not.toHaveBeenCalled();
  expect(api.saveComfyEndpoint).not.toHaveBeenCalled();
});

it("removes workflow import/authoring diagnostics entry without removing Task diagnostics", async () => {
  const oldEntry = vi.fn();
  await page({ onOpenWorkflowDiagnostics: oldEntry });
  expect(screen.queryByRole("button", { name: /工作流包诊断|高级.*Lab/ })).toBeNull();
  expect(screen.getByRole("region", { name: "执行诊断" })).toBeTruthy();
  expect(screen.getByText(/生成工作流由软件内置提供/)).toBeTruthy();
  expect(oldEntry).not.toHaveBeenCalled();
});

it("tests authenticated profiles via backend profile id, isolates proxy flags, and allows cancelling pending migration on default root", async () => {
  api.getComfySettings.mockResolvedValue({ ...applied, allowSystemProxy: true });
  api.getStorageSummary.mockResolvedValue({
    currentDataRoot: "C:\\AIStudioData",
    defaultDataRoot: "C:\\AIStudioData",
    persistedCustomRoot: null,
    pendingMigrationTarget: "D:\\AIStudioData",
    envOverrideActive: false,
    databaseBytes: 1024,
    logsBytes: 512,
    projectsTotalBytes: 2048,
    projects: [],
  });
  api.cancelPendingDataRootMigration.mockResolvedValue(undefined);
  api.listComfyEnvironmentProfiles.mockResolvedValue([
    { id: "cloud-auth", name: "云端鉴权", endpoint: "https://gpu.example.com/comfy", authConfigured: true, allowSystemProxy: true, createdAt: "", updatedAt: "" },
    { id: "local-noproxy", name: "本机直连", endpoint: "http://127.0.0.1:8189", authConfigured: false, allowSystemProxy: false, createdAt: "", updatedAt: "" },
  ]);
  api.testComfyEnvironmentProfile.mockImplementation(async (id) => id === "cloud-auth"
    ? { connected: true, endpoint: "https://gpu.example.com/comfy", version: "cloud", gpu: [], nodeCount: 10 }
    : { connected: true, endpoint: "http://127.0.0.1:8189", version: "local", gpu: [], nodeCount: 4 });
  api.testComfyConnection.mockResolvedValue({ connected: true, endpoint: "http://127.0.0.1:8189", version: "local", gpu: [], nodeCount: 4 });

  await page();
  const cloudCard = within(await screen.findByRole("article", { name: "ComfyUI 环境 云端鉴权" }));
  fireEvent.click(cloudCard.getByRole("button", { name: "测试" }));
  await cloudCard.findByText(/已连接 · ComfyUI cloud/);
  expect(api.testComfyEnvironmentProfile).toHaveBeenCalledWith("cloud-auth");

  const localCard = within(screen.getByRole("article", { name: "ComfyUI 环境 本机直连" }));
  fireEvent.click(localCard.getByRole("button", { name: "测试" }));
  await localCard.findByText(/已连接 · ComfyUI local/);
  expect(api.testComfyEnvironmentProfile).toHaveBeenCalledWith("local-noproxy");
  expect(api.testComfyConnection).not.toHaveBeenCalled();

  fireEvent.click(await screen.findByRole("button", { name: "取消待迁移" }));
  await screen.findByText(/已取消待执行的数据目录迁移/);
  expect(api.cancelPendingDataRootMigration).toHaveBeenCalledTimes(1);
});

it("tests a token-free profile by id even when the active endpoint has credentials", async () => {
  api.testComfyEnvironmentProfile.mockRejectedValue(new Error("档案没有认证令牌"));
  api.listComfyEnvironmentProfiles.mockResolvedValue([{ ...profile, endpoint: applied.endpoint, authConfigured: false }]);
  api.getComfySettings.mockResolvedValue({ ...applied, authConfigured: true });
  await page();
  const card = within(await screen.findByRole("article", { name: "ComfyUI 环境 测试环境" }));
  fireEvent.click(card.getByRole("button", { name: "测试" }));
  await waitFor(() => expect(api.testComfyEnvironmentProfile).toHaveBeenCalledWith(profile.id));
  expect(api.testComfyConnection).not.toHaveBeenCalled();
  expect((await card.findByRole("alert")).textContent).toBe("操作失败，请查看技术详情。");
  expect(card.queryByText(/已连接/)).toBeNull();
});

it("shows both roots and requires confirmation before switching to the existing default database", async () => {
  api.getStorageSummary.mockResolvedValue({
    currentDataRoot: "D:/current", defaultDataRoot: "C:/original", defaultDatabaseProjectCount: 2,
    persistedCustomRoot: "D:/current", envOverrideActive: false, projects: [],
    databaseBytes: 0, logsBytes: 0, projectsTotalBytes: 0,
  });
  api.resetDataRoot.mockResolvedValue(undefined);
  await page();
  fireEvent.click(await screen.findByRole("button", { name: "切回默认数据库" }));
  expect(screen.getByText(/当前：D:\/current.*C:\/original.*2 个已有项目.*不是迁移/)).toBeTruthy();
  expect(api.resetDataRoot).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "确认切回旧库" }));
  await waitFor(() => expect(api.resetDataRoot).toHaveBeenCalledOnce());
});

it("explains why rejected media is kept without claiming it is used by a shot", async () => {
  api.cleanupRejectedVideos.mockResolvedValue({
    inspected: 1, deletedCount: 0, skippedInUse: 1, freedBytes: 0,
    blockedReasons: ["该素材已经形成审核记录。"],
  });
  await page({ projectId: "fixture" });
  fireEvent.click(screen.getByRole("button", { name: "检查已退回视频" }));
  await screen.findByText(/未删除文件或审核历史。该素材已经形成审核记录/);
  expect(api.cleanupRejectedVideos).toHaveBeenCalledWith("fixture");
  expect(screen.queryByText(/仍在镜头引用中/)).toBeNull();
});
