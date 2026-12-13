import type { FolderImportUnfinished } from "../../types/folderBatchImport";

export function FolderImportRecovery({ operations, manifestSha256, busy, onAck, openShot, openBatch }: {
  operations: FolderImportUnfinished[];
  manifestSha256?: string;
  busy: boolean;
  onAck: (id: string) => void;
  openShot?: (id: string) => unknown;
  openBatch?: (id: string) => void;
}) {
  return operations.map(op => <div key={op.id} className="folder-import-error">
    <p role="alert">{op.manifestSha256 === manifestSha256
      ? "当前清单有一份未核对的导入记录，核对后才能重新导入。"
      : `有一份未核对的导入记录（阶段 ${op.stage}）。`}已写入的内容不会自动删除，也不会自动启动生产。</p>
    <p>当前仍存在：{op.shots.length} 个镜头、{op.entities.length} 个实体、{op.assets.length} 件素材{op.batch ? "、1 个生产批次" : ""}。</p>
    {op.unverifiedFiles && <p>中断时未入库的素材文件未确认是否已清理。</p>}
    <details>
      <summary>查看已写入的记录</summary>
      <ul>
        {op.shots.map(shot => <li key={shot.id}>{openShot
          ? <button type="button" onClick={() => openShot(shot.id)}>镜头：{shot.name}</button>
          : <>镜头：{shot.name}</>}</li>)}
        {op.entities.map(entity => <li key={entity.id}>实体：{entity.name}</li>)}
        {op.assets.map(asset => <li key={asset.id}>素材：{asset.name}</li>)}
        {op.batch && <li>{openBatch
          ? <button type="button" onClick={() => openBatch(op.batch!.id)}>批次：{op.batch.name}</button>
          : <>批次：{op.batch.name}</>}</li>}
      </ul>
    </details>
    <button type="button" disabled={busy} onClick={() => onAck(op.id)}>标记已人工核对（不删除数据）</button>
  </div>);
}
