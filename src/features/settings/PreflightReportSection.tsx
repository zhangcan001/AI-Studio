import { formatDateTime, formatFileSize } from "../../i18n/statusLabels";
import type { ComfyPreflightReport } from "../../types/settings";

export function formatVram(free?: number | null, total?: number | null): string {
  if (free == null && total == null) return "--";
  return `${free == null ? "--" : formatFileSize(free)} 空闲 / ${total == null ? "--" : formatFileSize(total)} 总量`;
}

function preflightStatusClass(status: ComfyPreflightReport["status"]): string {
  if (status === "READY") return "comfy-connected";
  if (status === "WARNING") return "comfy-incompatible";
  return "comfy-offline";
}

function preflightStatusLabel(status: ComfyPreflightReport["status"]): string {
  if (status === "READY") return "通过 · 当前预检通过";
  if (status === "WARNING") return "警告 · 存在警告";
  return "已阻断 · 预检发现阻断问题";
}

function preflightStatusDescription(status: ComfyPreflightReport["status"]): string {
  if (status === "READY") return "当前已知依赖可用";
  if (status === "WARNING") return "预检有警告，请检查已知依赖";
  return "请先处理预检发现的阻断问题";
}

export function PreflightReportView({ report }: { report: ComfyPreflightReport }) {
  const workflowSummary = report.workflowSummary;
  return (
    <div>
      <p className="settings-notice" role="status">
        <span className={`status-pill ${preflightStatusClass(report.status)}`}>{preflightStatusLabel(report.status)}</span>{" "}
        {preflightStatusDescription(report.status)} · 检查于 {formatDateTime(report.checkedAt)}
      </p>
      <dl className="settings-list settings-comfy-summary">
        <div><dt>环境</dt><dd>{report.endpoint}</dd></div>
        <div><dt>ComfyUI</dt><dd>{report.comfyuiVersion ?? "--"}</dd></div>
        <div><dt>解释器版本</dt><dd>{report.pythonVersion ?? "--"}</dd></div>
        <div><dt>连接</dt><dd>{report.connection}</dd></div>
        <div><dt>GPU</dt><dd>{report.gpu ?? "不可用"}</dd></div>
        <div><dt>VRAM</dt><dd>{formatVram(report.vramFree, report.vramTotal)}</dd></div>
        <div><dt>节点数量</dt><dd>{report.nodeCount ?? "--"}</dd></div>
        <div><dt>活动任务</dt><dd>{report.activeTaskCount}</dd></div>
        <div><dt>生产队列</dt><dd>{report.productionBusy ? "运行中" : "空闲"}</dd></div>
        <div><dt>运行时</dt><dd>{report.runtimeBusy ? "忙碌" : "空闲"}</dd></div>
        <div><dt>工作流</dt><dd>{workflowSummary.workflowReady} 可用 / {workflowSummary.workflowBlocked} 不可用 / {workflowSummary.workflowTotal} 总计</dd></div>
      </dl>
      {workflowSummary.items?.length ? (
        <div className="settings-endpoint-form settings-preflight-workflows">
          <h4>工作流明细</h4>
          {workflowSummary.items.map((workflow) => (
            <p key={`${workflow.name}-${workflow.version ?? ""}`} className={workflow.status === "READY" ? "settings-notice" : "settings-warning"}>
              {workflow.name}{workflow.version ? ` · ${workflow.version}` : ""} · {workflow.status === "READY" ? "可用" : workflow.status === "DISABLED" ? "已禁用" : "不可用"}
              {workflow.missingNodes?.length ? ` · 缺少：${workflow.missingNodes.join("、")}` : ""}
              {workflow.reason ? ` · ${workflow.reason}` : ""}
            </p>
          ))}
        </div>
      ) : null}
      <div className="settings-endpoint-form">
        <h4>问题</h4>
        {!report.issues.length && <p className="settings-notice">未发现阻塞问题。</p>}
        {report.issues.map((issue, index) => (
          <div className={issue.severity === "ERROR" ? "settings-warning" : issue.severity === "WARNING" ? "settings-warning" : "settings-notice"} key={`${issue.code}-${index}`}>
            <strong>{issue.title}</strong>
            <p>{issue.detail}</p>
            {issue.missingNodes?.length ? <p>缺少：{issue.missingNodes.join("、")}</p> : null}
            {issue.suggestedAction && <p>建议：{issue.suggestedAction}</p>}
          </div>
        ))}
      </div>
    </div>
  );
}
