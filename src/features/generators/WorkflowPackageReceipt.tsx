import type { CapabilityIssueView, WorkflowPackageInstallView } from "../../types/workflowOnboarding";

export function dependencyMessage(state: string): string {
  if (state === "COMFY_OFFLINE" || state === "OFFLINE") return "ComfyUI 当前离线。启动 ComfyUI 后再检测。";
  if (state === "MISSING_NODES") return "本地缺少工作流所需节点。";
  if (state === "INCOMPATIBLE_INPUT_VALUES" || state === "INCOMPATIBLE") return "本地模型或节点参数与工作流不兼容。";
  if (state === "READY") return "运行环境检测通过。";
  return "工作流尚未通过本地运行环境检查。";
}

function packageAvailabilityMessage(receipt: WorkflowPackageInstallView, inBatch: boolean): string {
  if (receipt.runnable && inBatch) return "本地检测通过。安装不会替换清单里的生成器，也不会启动生产。";
  if (receipt.runnable) return "已通过本地检测，可从生成器下拉框选用。未改动项目绑定，也未启动生成。";
  if (!receipt.isCurrent) return "已保留为其他版本，未改变当前工作流版本。";
  if (receipt.capability !== "READY") return dependencyMessage(receipt.capability);
  if (receipt.category === "image") return "图片工作流已保留，不会出现在视频生成器中。";
  if (!receipt.enabled) return "检测通过，但此版本未启用。";
  return "本地检测通过，但当前不在可选视频生成器列表。";
}

export function DependencyDetails({ issues }: { issues: CapabilityIssueView[] }) {
  if (!issues.length) return null;
  return <ul>{issues.map((issue, index) => <li key={index}>{issue.message}</li>)}</ul>;
}

export function WorkflowPackageReceipt({receipt, disabled, onRecheck, inBatch = false}: {
  receipt: WorkflowPackageInstallView;
  disabled: boolean;
  onRecheck: () => void;
  inBatch?: boolean;
}) {
  return <article className="custom-workflow-review" aria-label="工作流包安装结果">
    <h3>{receipt.status === "INSTALLED" ? "工作流包已安装" : "工作流包已存在"}：{receipt.name}</h3>
    <p>工作流 {receipt.workflowVersion} · 配方 {receipt.recipeVersion}</p>
    <p role="status">{packageAvailabilityMessage(receipt, inBatch)}</p>
    <DependencyDetails issues={receipt.issues} />
    {receipt.canRecheck && !receipt.runnable && <button type="button" disabled={disabled} onClick={onRecheck}>
      {receipt.enabled ? "重新检测运行环境" : "重新检测并启用此版本"}
    </button>}
  </article>;
}
