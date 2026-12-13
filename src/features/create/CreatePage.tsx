import { useCreateController, type CreateProps } from "./CreateController";
import { GeneratorPanel } from "./CreateInputs";
import { CandidatePanel } from "./CreateResults";
import { CreateComposer } from "./CreateComposer";
import { MediaLightboxScope } from "./CreateMediaPreview";
import { fieldLabel } from "./createModel";
import "./CreatePage.css";
import { CreateVideoWorkspace } from "./CreateVideoWorkspace";
import { useEffect, useRef } from "react";
interface PageProps extends CreateProps { embedded?: boolean; onContextChange?: () => void }
export function CreatePage(props: PageProps) {
  const c = useCreateController(props);
  const advancedRef = useRef<HTMLDetailsElement>(null);
  useEffect(() => { if (c.context) props.onContextChange?.(); }, [c.context, props.onContextChange]);
  useEffect(() => {
    const closeOnOutside = (e: MouseEvent) => {
      if (advancedRef.current?.open && e.target instanceof Node && !advancedRef.current.contains(e.target)) advancedRef.current.open = false;
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && advancedRef.current?.open) { advancedRef.current.open = false; return; }
      if (!e.altKey || e.ctrlKey || e.metaKey || c.busy || c.videoInputs.busy) return;
      const shots = c.context?.shots ?? [];
      if (shots.length < 2) return;
      const idx = shots.findIndex(s => s.id === props.route.shotId);
      if (e.key === "ArrowUp" || e.key === "[") {
        e.preventDefault();
        const prev = shots[idx > 0 ? idx - 1 : shots.length - 1];
        if (prev) c.selectShot(prev.id);
      } else if (e.key === "ArrowDown" || e.key === "]") {
        e.preventDefault();
        const next = shots[idx >= 0 && idx < shots.length - 1 ? idx + 1 : 0];
        if (next) c.selectShot(next.id);
      }
    };
    document.addEventListener("mousedown", closeOnOutside);
    window.addEventListener("keydown", onKey);
    return () => { document.removeEventListener("mousedown", closeOnOutside); window.removeEventListener("keydown", onKey); };
  }, [c, props.route.shotId]);
  const formalDuration = c.context?.selectedShot?.values.duration_seconds;
  if (c.loading) return <div className="create-page" role="status">正在载入创作上下文…</div>;
  if (!c.context) return <div className="create-page"><p role="alert">{c.error ?? "无法读取项目"}</p></div>;
  if (props.route.stage === "image") return <MediaLightboxScope><section className="create-page create-history" aria-label="历史图片查看">
    <header className="create-header"><h1>历史图片</h1><label>镜头<select aria-label="镜头" value={props.route.shotId ?? ""} disabled={c.busy} onChange={e => c.selectShot(e.target.value)}><option value="">请选择镜头</option>{c.context.shots.map(shot => <option key={shot.id} value={shot.id}>{shot.name}</option>)}</select></label></header>
    <p role="note">此入口仅保留历史图片查看与既有结果选用，不再提供新图片生成。外部图片可用于视频创作。</p>
    <div><button type="button" onClick={() => props.navigate({ ...props.route, stage: "video", surface: undefined })}>视频创作</button><button type="button" onClick={() => props.navigate({ kind: "runs", projectId: props.route.projectId, filter: "tasks", context: { shotId: props.route.shotId, stage: "IMAGE" } })}>历史运行与来源</button></div>
    {c.error && <p role="alert">{c.error}</p>}
    {c.context.selectedShot ? <CandidatePanel controller={c} route={props.route} /> : <p>选择镜头查看历史结果。</p>}
  </section></MediaLightboxScope>;
  if (!c.context.shots.length) return <div className="create-page create-empty"><h1>开始创作</h1><p>在当前项目中创建第一个镜头。</p>{c.error && <p role="alert">{c.error}</p>}<button className="primary" disabled={c.busy} onClick={() => void c.createShot()}>创建第一个镜头</button></div>;
  return <MediaLightboxScope><div className={`create-page create-video-workbench${props.embedded ? " create-embedded" : ""}`}><header className="create-header">{!props.embedded && <button type="button" className="create-back" onClick={() => void c.openStoryboard()}>← 分镜工作台</button>}<div>{props.embedded ? <h2>{c.context.selectedShot?.summary.name ?? "选择镜头"}</h2> : <h1>视频创作</h1>}{!props.embedded && <small>{c.context.projectName} / {c.context.selectedShot?.summary.name ?? "单镜头"}</small>}</div>{!props.embedded && <label title="快捷键：Alt+↑ / Alt+↓ 切换上下镜头">镜头<select aria-label="镜头" value={props.route.shotId ?? ""} disabled={c.busy || c.videoInputs.busy} onChange={e => c.selectShot(e.target.value)}><option value="">请选择镜头</option>{c.context.shots.map(shot => <option key={shot.id} value={shot.id}>{shot.name}</option>)}</select></label>}
    <button type="button" disabled={c.busy} onClick={() => void c.createShot()}>+ 新建镜头</button>
    <details ref={advancedRef} className="create-advanced"><summary>高级</summary><div className="create-advanced-menu"><button type="button" onClick={() => { if (advancedRef.current) advancedRef.current.open = false; c.openAdvanced("batch"); }}>批量镜头 / 外部素材绑定</button><button type="button" onClick={() => { if (advancedRef.current) advancedRef.current.open = false; c.openAdvanced("production"); }}>生产包 / 批量导入</button><button type="button" onClick={() => { if (advancedRef.current) advancedRef.current.open = false; c.openAdvanced("generators"); }}>项目生成器设置</button></div></details></header>
    {c.draftConflict && c.context.selectedShot && <details className="creation-draft-conflict">
      <summary>正式分镜已更新，当前保留未保存的草稿。展开比较</summary>
      <p>正式生成器：{c.generators.find(g => g.selectionRef === c.context?.selectedShot?.selectionRef)?.name ?? "未配置或不可用"}
        {" · "}正式时长：{formalDuration?.type === "integer" || formalDuration?.type === "number" ? formalDuration.value + " 秒" : "未设置"}</p>
      <p>正式提示词：{c.context.selectedShot.prompt || "（空）"}</p>
    </details>}
    {!c.generator && c.error && <p role="alert">{c.error}</p>}
    {c.libraryIntent && <section className="create-library-intent" aria-label="资源库复用意图"><h2>来自资源库 · 绑定到正式输入</h2>{c.libraryIntent.kind === "asset" ? <><p>选择镜头和输入位置后应用素材；应用不会开始生成，也不影响已准备的批次。</p>{c.libraryNeedsGeneratedVideoConfirm&&<label><input type="checkbox" checked={c.generatedVideoConfirm} onChange={e=>c.setGeneratedVideoConfirm(e.target.checked)}/>确认将生成视频仅作为视频参考绑定（不抽帧为首帧）</label>}{c.librarySlots.map(field=><button type="button" key={field.key} disabled={c.busy || !c.context?.selectedShot || !c.libraryApplyReady || (c.libraryNeedsGeneratedVideoConfirm && !c.generatedVideoConfirm)} onClick={()=>void c.applyLibraryAsset(field.key)}>应用到{fieldLabel(field)}</button>)}{c.libraryRejectReason&&<p role="status">{c.libraryRejectReason}</p>}{!c.librarySlots.length&&!c.libraryRejectReason&&<p>当前生成器没有兼容输入，请明确选择其他生成器。</p>}</> : c.libraryIntent.kind === "context" ? <p>{c.libraryIntent.message}，尚未自动应用。</p> : <p>当前生成器没有可应用提示词的输入，请明确选择其他生成器；选择镜头后才能应用。</p>}</section>}
    {!c.context.selectedShot ? <p>选择一个镜头开始创作。</p> : <>
      <div className="create-content">{!props.embedded && <main id="create-inputs" tabIndex={-1} aria-label="创作输入" className="create-inputs"><fieldset disabled={c.busy}><GeneratorPanel controller={c} /></fieldset></main>}<CreateVideoWorkspace key={JSON.stringify([props.route.projectId,props.route.shotId,c.selection])} controller={c} route={props.route} /></div>
      <CreateComposer controller={c} />
      {props.embedded && <details className="create-embedded-generator"><summary>切换生成器与模式卡片</summary><div id="create-inputs" tabIndex={-1} aria-label="创作输入" className="create-inputs"><fieldset disabled={c.busy}><GeneratorPanel controller={c} /></fieldset></div></details>}
    </>}
  </div></MediaLightboxScope>;
}
