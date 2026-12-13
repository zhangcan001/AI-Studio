import { formatFileSize } from "../../i18n/statusLabels";
import type { StorageSummaryView } from "../../types/settings";

interface SettingsStorageSectionProps {
  projectId?: string;
  storageSummary?: StorageSummaryView;
  storageBusy: boolean;
  onRefresh: () => void;
  onOpenDirectory: (target: "data" | "logs" | "backups") => void;
  onRequestMigrate: () => void;
  onCancelPendingMigration: () => void;
  onResetDataRoot: () => void;
  onWalCheckpoint: () => void;
  onRequestCleanupRejected: () => void;
}

export function SettingsStorageSection({
  projectId,
  storageSummary,
  storageBusy,
  onRefresh,
  onOpenDirectory,
  onRequestMigrate,
  onCancelPendingMigration,
  onResetDataRoot,
  onWalCheckpoint,
  onRequestCleanupRejected,
}: SettingsStorageSectionProps) {
  return (
    <section className="settings-card" aria-labelledby="settings-storage-title">
      <div className="settings-card-heading">
        <div>
          <h3 id="settings-storage-title">存储与数据管理</h3>
          <p>所有项目、提示词、参考图与视频均保存在本机数据目录；可随时迁移到非系统盘或检查已退回视频的保留原因。</p>
        </div>
        <button type="button" className="quiet-button" onClick={onRefresh} disabled={storageBusy}>
          {storageBusy ? "统计中……" : "刷新空间统计"}
        </button>
      </div>
      {storageSummary && (
        <dl className="settings-list settings-storage-grid">
          <div><dt>当前数据目录</dt><dd>{storageSummary.currentDataRoot}</dd></div>
          <div><dt>磁盘可用空间</dt><dd>{storageSummary.freeBytes != null ? `${formatFileSize(storageSummary.freeBytes)} 可用${storageSummary.totalBytes != null ? ` / ${formatFileSize(storageSummary.totalBytes)}` : ""}` : "--"}</dd></div>
          <div><dt>项目素材总计</dt><dd>{formatFileSize(storageSummary.projectsTotalBytes)}（{storageSummary.projects.length} 个项目）</dd></div>
          <div><dt>数据库 / 日志</dt><dd>{formatFileSize(storageSummary.databaseBytes)} / {formatFileSize(storageSummary.logsBytes)}</dd></div>
        </dl>
      )}
      {storageSummary?.pendingMigrationTarget && <p className="settings-notice" role="status">待迁移目录：{storageSummary.pendingMigrationTarget}。关闭应用后，下次启动前执行迁移，原目录保留。</p>}
      {storageSummary?.persistedCustomRoot && !storageSummary.envOverrideActive && (
        <p className="settings-notice" role="status">下次启动配置的自定义目录：{storageSummary.persistedCustomRoot}</p>
      )}
      <div className="settings-actions">
        <button type="button" onClick={() => onOpenDirectory("data")}>打开数据目录</button>
        <button type="button" onClick={() => onOpenDirectory("logs")}>打开日志目录</button>
        <button type="button" onClick={() => onOpenDirectory("backups")}>打开数据库备份目录</button>
        <button type="button" onClick={onRequestMigrate} disabled={storageBusy || Boolean(storageSummary?.envOverrideActive)}>一键迁移数据目录（迁出 C 盘）</button>
        {storageSummary?.pendingMigrationTarget && !storageSummary.envOverrideActive && (
          <button type="button" className="quiet-button" onClick={onCancelPendingMigration} disabled={storageBusy}>取消待迁移</button>
        )}
        {storageSummary?.persistedCustomRoot && !storageSummary.envOverrideActive && (
          <button type="button" className="quiet-button" onClick={onResetDataRoot} disabled={storageBusy || Boolean(storageSummary.pendingMigrationTarget) || storageSummary.defaultDatabaseProjectCount == null}>切回默认数据库</button>
        )}
        <button type="button" className="quiet-button" onClick={onWalCheckpoint} disabled={storageBusy}>整理数据库日志</button>
        {projectId && (
          <button type="button" className="quiet-button" onClick={onRequestCleanupRejected} disabled={storageBusy}>
            检查已退回视频
          </button>
        )}
      </div>
    </section>
  );
}
