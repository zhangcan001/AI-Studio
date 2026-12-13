import type { GeneratorBindingSummary, RunRef } from "./types";

const messages = {
  BOARD_ROW_INVALID: "本次没有创建任何镜头，已导入素材保留。",
  BOARD_OPERATION_CONFLICT: "这个操作编号对应其他请求，请先核对原回执。",
  STALE_PREVIEW: "预览已过期，请重新校验。",
  INVALID_RUN_CURSOR: "运行列表条件已变动，请从第一页刷新。",
  SHOT_RUN_SCOPE_MISMATCH: "有分镜已删除或不属于当前项目，请刷新。",
  EXPORT_REJECTED_CONFIRMATION_REQUIRED: "已选用视频中包含后来被退回的候选，请明确确认后再导出。",
  RESULT_REJECTED: "此视频已退回，请先重新审核后再选用。",
  ENTITY_REFERENCE_INVALID: "角色或场景引用未就绪：请在当前镜头选择 REF2VA 并应用参考图；修改项目默认生成器不会替换已有镜头。",
  SHOT_VIDEO_INPUT_CONFLICT: "镜头输入已被更新，请刷新后重新保存；当前修改未覆盖服务器。",
  SHOT_VIDEO_INPUT_COMBINATION_INVALID: "参考图最多 9 个、参考视频最多 3 个、参考音频最多 3 个，合计不超过 12 个，且不能只有音频。",
  BLOCKED_BY_METADATA: "参考媒体缺少可用时长元数据，请重新探测或重新导入后再生成。",
  VIDEO_INPUT_REQUIRED: "当前 Recipe 还缺少正式视频输入，请绑定外部导入素材。",
  VIDEO_KEYFRAME_REQUIRED: "请为当前视频模式绑定正式首帧图片（外部导入）。",
  VIDEO_KEYFRAME_SHA256_MISSING: "已选图片关键帧缺少内容校验值，请重新选择外部导入素材。",
  VIDEO_INPUT_DURATION_INVALID: "参考视频或音频时长不在允许范围，或元数据不完整。",
  VIDEO_INPUT_ASSET_INVALID: "正式输入素材不可用或不存在，请重新绑定外部导入素材。",
  INPUT_EXTERNAL_IMAGE_REQUIRED: "图片槽位只接受外部导入的源图片，不能使用生成图。",
  REF2VA_REFERENCES_REQUIRED: "全能参考至少需要参考图或参考视频；请绑定外部导入素材。",
  REF2VA_REFERENCE_LIMIT_EXCEEDED: "参考图片数量超过当前工作流允许的上限。",
  INPUT_REQUIRED: "请填写或绑定必需输入。",
  VIDEO_INPUT_INVALID: "视频输入不可用或不属于当前 Recipe，请重新选择受管理素材。",
  LIBRARY_DELETE_CONFIRMATION_REQUIRED: "请先查看删除影响并明确确认。",
  LIBRARY_DELETE_BLOCKED: "资源仍有受保护的引用，不能删除。请刷新使用位置。",
  LIBRARY_EDIT_INVALID: "修改未保存，请检查名称、正文或成员是否有效。",
  LIBRARY_RESOURCE_NOT_FOUND: "资源已删除或不属于当前项目，请返回资源库。",
  LIBRARY_QUERY_INVALID: "资源库查询已变化，请重新加载当前分类。",
  MISSING_INPUT: "请填写必需输入。",
  INPUT_TYPE_MISMATCH: "输入类型不匹配，请重新选择。",
  DURATION_TOO_LONG: "镜头时长最长 11 秒（显存限制），请改短后再生成。",
  INPUT_OUT_OF_RANGE: "输入超出允许范围或数量，请调整。",
  ASSET_PROJECT_MISMATCH: "输入素材不属于当前项目。",
  ASSET_TYPE_MISMATCH: "输入素材类型不匹配。",
  ASSET_UNAVAILABLE: "输入素材不存在或无法读取，请重新选择。",
  MEDIA_VERIFY_UNAVAILABLE: "当前无法完成媒体检查，请稍后重试。",
  ASSET_THUMBNAIL_UNAVAILABLE: "缩略图不可用；仍可打开资源详情。",
  RUNTIME_BLOCKED: "运行环境暂时不可用，请检查连接或稍后重试。",
  PROJECT_NOT_FOUND: "项目不存在，请返回项目列表。",
  PROJECT_SCOPE_VIOLATION: "无法访问其他项目的数据。",
  GENERATOR_UNAVAILABLE: "生成器当前不可用，请重新选择。",
  GENERATOR_BINDING_CONFLICT: "生成器设置已被更新，请查看最新设置后再保存。",
  RUN_CURSOR_UNSUPPORTED: "当前运行列表暂不支持历史分页。",
  RUN_REVIEW_CONFLICT: "审核状态已更新，请刷新后重试。",
  RUN_REVIEW_INVALID: "此结果当前不能提交审核。",
  RUN_RESULT_NOT_FOUND: "结果不存在或不属于此运行。",
  RUN_NOT_STARTABLE: "当前运行不能启动，请检查输入或运行状态。",
  RUN_START_BLOCKED: "当前无法启动，请检查运行环境和输入。",
  RUN_PAUSE_UNSUPPORTED: "此运行当前不支持暂停。",
  RUN_CANCEL_UNSUPPORTED: "此运行当前不能取消；已完成结果和历史会保留。",
  RUN_NOT_FOUND: "运行不存在或不属于当前项目。",
  RUN_NOT_RETRYABLE: "当前运行不能自动恢复，请检查运行状态。",
  EDIT_INPUT_REQUIRED: "请先修正输入，再创建新的生成任务。",
  INVALID_INPUT: "输入无效，请检查后重试。",
  PROJECT_READ_FAILED: "暂时无法读取项目，请稍后重试。",
  INTERNAL_ERROR: "暂时无法完成操作，请稍后重试。",
} as const;
export type ProductErrorCode = keyof typeof messages;
export interface ProductErrorDetails {
  rejectedAssetIds?: string[];
  actionLocation?: { projectId: string; runRef: RunRef; shotId: string | null; stage: string | null };
  field?: string;
  inputRow?: number;
  inputReason?: string;
  action?: string;
  retryable: boolean;
  currentBinding?: GeneratorBindingSummary;
  technicalDetails?: unknown;
}
export class ProductError extends Error {
  constructor(readonly code: ProductErrorCode, message: string, readonly details: ProductErrorDetails) {
    super(message);
    this.name = "ProductError";
  }
}
function record(value: unknown): value is Record<string, unknown> { return typeof value === "object" && value !== null; }
function knownCode(value: unknown): value is ProductErrorCode { return typeof value === "string" && Object.prototype.hasOwnProperty.call(messages, value); }
function binding(value: unknown): GeneratorBindingSummary | undefined {
  if (!record(value) || typeof value.stage !== "string" || typeof value.mode !== "string" || typeof value.selectionRef !== "string" || typeof value.bindingInstanceId !== "string" || typeof value.revision !== "number") return undefined;
  return { stage: value.stage, mode: value.mode, selectionRef: value.selectionRef, bindingInstanceId: value.bindingInstanceId, revision: value.revision };
}
function actionLocation(value: unknown): ProductErrorDetails["actionLocation"] {
  if (!record(value) || typeof value.projectId !== "string" || !record(value.runRef) || typeof value.runRef.id !== "string") return undefined;
  const source = value.runRef.source;
  if (source !== "task" && source !== "queue-batch" && source !== "production-run") return undefined;
  return { projectId: value.projectId, runRef: { source, id: value.runRef.id }, shotId: typeof value.shotId === "string" ? value.shotId : null, stage: typeof value.stage === "string" ? value.stage : null };
}
export function normalizeProductError(error: unknown): ProductError {
  if (error instanceof ProductError) return error;
  if (!record(error) || !knownCode(error.code)) return new ProductError("INTERNAL_ERROR", messages.INTERNAL_ERROR, { retryable: false, technicalDetails: error });
  const details = record(error.details) ? error.details : {};
  const message = error.code === "INVALID_INPUT" && error.message === "选用结果已变化，请重新导出。" ? error.message : messages[error.code];
  return new ProductError(error.code, message, {
    rejectedAssetIds: Array.isArray(details.rejectedAssetIds) && details.rejectedAssetIds.every(v => typeof v === "string") ? details.rejectedAssetIds : undefined,
    actionLocation: actionLocation(details.actionLocation),
    retryable: details.retryable === true,
    field: typeof details.field === "string" ? details.field : undefined,
    inputRow: typeof details.inputRow==="number" && Number.isInteger(details.inputRow) && details.inputRow>=1 && details.inputRow<=500 ? details.inputRow : undefined,
    inputReason: typeof details.inputReason==="string" && /^[\u4e00-\u9fff0-9、，。 ]{1,100}$/.test(details.inputReason) ? details.inputReason : undefined,
    action: typeof details.action === "string" ? details.action : undefined,
    currentBinding: binding(details.currentBinding),
    technicalDetails: details.technicalDetails,
  });
}
