import type { GeneratorOption } from "../../product/types";
import type { FolderImportGeneratorRebindings, FolderImportMode, FolderImportRow } from "../../types/folderBatchImport";
import { resolveBatchModeKey } from "./VisualBatchBoard";

const labels: Record<FolderImportMode, string> = {
  text: "文生视频", image: "单图视频", firstLast: "首尾帧", reference: "混合参考",
};

export function FolderGeneratorRebind({ rows, options, choices, dirty, busy, onChoose, onRecheck }: {
  rows: readonly FolderImportRow[];
  options: readonly GeneratorOption[];
  choices: FolderImportGeneratorRebindings;
  dirty: boolean;
  busy: boolean;
  onChoose: (key: string, selectionRef: string) => void;
  onRecheck: () => void;
}) {
  const groups = new Map<string, FolderImportRow[]>();
  for (const row of rows) {
    if (!row.rebindKey) continue;
    const shots = groups.get(row.rebindKey) ?? [];
    shots.push(row);
    groups.set(row.rebindKey, shots);
  }
  if (!groups.size) return null;
  return <fieldset disabled={busy} className="folder-import-guide-card">
    <legend>为本次导入替换失效配方</legend>
    <p>清单里的配方在当前库不可用于新视频。为受影响的镜头手动选择同模式配方，再重新校验素材和生成参数。不会修改原清单或项目默认配方。</p>
    {[...groups].map(([key, shots], ordinal) => {
      const mode = shots[0].mode;
      const candidates = options.filter(option => option.availability && option.mediaKind === "video" && resolveBatchModeKey(option) === mode);
      const choice = choices[key] ?? "";
      const hasChoice = candidates.some(candidate => candidate.selectionRef === choice);
      const accepted = Boolean(choice && shots.every(shot => shot.reboundSelectionRef === choice && shot.errors.length === 0));
      return <div key={key}>
        <label>{labels[mode]}配方 {ordinal + 1}（{shots.length} 个镜头）
          <select value={choice} onChange={event => onChoose(key, event.target.value)}>
            <option value="">不替换，保留原配方</option>
            {choice && !hasChoice && <option value={choice} disabled>上次选择已不可用</option>}
            {candidates.map(candidate => <option key={candidate.selectionRef} value={candidate.selectionRef}>
              {candidate.name} · {candidate.version}
            </option>)}
          </select>
        </label>
        {!candidates.length && <p>没有同模式的可选配方。先安装或启用支持此模式的工作流，再重新校验。</p>}
        {accepted && <p role="status">这组替换配方已通过校验。</p>}
      </div>;
    })}
    {dirty && <button type="button" className="primary" onClick={onRecheck}>应用配方并重新校验</button>}
  </fieldset>;
}
