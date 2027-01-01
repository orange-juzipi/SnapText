import { tauriInvoke } from "@/lib/tauri";
import type {
  AppConfig,
  ImagePreprocessOptions,
  HistoryRecord,
  Page,
  OcrTextResult,
  OverlayTranslationPayload,
  Region,
  ScreenshotPayload,
  TranslationRequest,
  TranslationResult,
  VoiceInputResult,
  VocabularyChange,
  VocabularyDraft,
  VocabularyEntry,
  VocabularyKey,
  VocabularyUpdate,
  PinnedResultPayload,
  TextTranslationContext,
  ImageTranslationContext,
} from "@/lib/types";

export const events = {
  vocabularyChanged: "snaptext://vocabulary-changed",
  favoritesChanged: "snaptext://favorites-changed",
  configChanged: "snaptext://config-changed",
  overlayScreenshot: "snaptext://overlay-screenshot",
  overlayTranslation: "snaptext://overlay-translation",
  overlayOcrStarted: "snaptext://overlay-ocr-started",
  overlayOcrFailed: "snaptext://overlay-ocr-failed",
  overlayOcr: "snaptext://overlay-ocr",
  resultTranslation: "snaptext://result-translation",
  resultSelection: "snaptext://result-selection",
  selectionText: "snaptext://selection-text",
  resultSelectionFailed: "snaptext://result-selection-failed",
  resultSnapshot: "snaptext://result-snapshot",
  resultWindowState: "snaptext://result-window-state",
  voiceInputPartial: "snaptext://voice-input-partial",
} as const;

export function getConfig() {
  return tauriInvoke<AppConfig>("get_config");
}

/** 查询云翻译公开健康状态。 */
export function getCloudHealth() {
  return tauriInvoke<Record<string, unknown>>("get_cloud_health");
}

export function updateConfig(config: AppConfig) {
  return tauriInvoke<AppConfig>("update_config", { config });
}

export function getHistory(limit = 50) {
  return tauriInvoke<HistoryRecord[]>("get_history", { limit });
}

/** Searches local history with optional text, source, and inclusive date bounds. */
export function searchHistory(
  query?: string,
  source?: string,
  from?: number,
  to?: number,
  limit = 50,
) {
  return tauriInvoke<HistoryRecord[]>("search_history", { query, source, from, to, limit });
}

/** 按本地日期、来源和原文或译文关键字读取历史。 */
export function searchHistoryPage(page: number, query?: string, source?: string, from?: number, to?: number) {
  return tauriInvoke<Page<HistoryRecord>>("search_history_page", { page, query, source, from, to });
}

/** 由平台写入下载目录并返回实际路径。 */
export function exportHistory(content: string, format: "markdown" | "json") {
  return tauriInvoke<string>("export_history", { content, format });
}

/** 读取收藏当前页，纯原文和译文分别筛选。 */
export function searchFavorites(page: number, query: string, source: string, kind: string) {
  return tauriInvoke<Page<HistoryRecord>>("search_favorites", { page, query, source: source || undefined, kind: kind || undefined });
}

/** 收藏和取消均指定最终状态，重试时不会反转。 */
export function setFavorite(snapshot: PinnedResultPayload, favorite: boolean) {
  return tauriInvoke<void>("set_favorite", { snapshot, favorite });
}

/** 按请求顺序返回状态，查询不传图片行或词典内容。 */
export function getFavoriteStates(keys: Array<Pick<PinnedResultPayload, "source_text" | "translated_text" | "target_lang">>) {
  return tauriInvoke<boolean[]>("get_favorite_states", { keys });
}

/** 读取一页符合语言和掌握状态的生词。 */
export function searchVocabulary(page: number, query: string, language: string, mastered?: boolean) {
  return tauriInvoke<Page<VocabularyEntry>>("search_vocabulary", { page, query, language: language || undefined, mastered });
}

/** 由存储层决定新增还是补充已有词条。 */
export function addVocabulary(draft: VocabularyDraft) {
  return tauriInvoke<VocabularyEntry>("add_vocabulary", { draft });
}

/** 同名编辑先返回冲突记录，由用户明确选择是否合并。 */
export function updateVocabulary(id: number, update: VocabularyUpdate) {
  return tauriInvoke<VocabularyChange>("update_vocabulary", { id, update });
}

/** 删除单个生词。 */
export function deleteVocabulary(id: number) {
  return tauriInvoke<void>("delete_vocabulary", { id });
}

/** 批量读取词典的收录标记。 */
export function getVocabularyStates(keys: VocabularyKey[]) {
  return tauriInvoke<boolean[]>("get_vocabulary_states", { keys });
}

/** Removes one local history record by id. */
export function deleteHistory(id: number) {
  return tauriInvoke<void>("delete_history", { id });
}

export function clearHistory() {
  return tauriInvoke<void>("clear_history");
}

/** Opens a specific macOS privacy pane so the user can grant a required permission. */
export function openSystemSettings(section: "screen_recording" | "accessibility" | "microphone") {
  return tauriInvoke<void>("open_system_settings", { section });
}

/** Loads the latest result snapshot when the independent result window opens. */
export function getResultSnapshot() {
  return tauriInvoke<PinnedResultPayload | null>("get_result_snapshot");
}

export function screenshotFull() {
  return tauriInvoke<ScreenshotPayload>("screenshot_full");
}

/** 单次识别模式随截图会话传递，快捷键默认跟随设置。 */
export function startScreenshotOverlay(translateAfterOcr?: boolean) {
  return tauriInvoke<ScreenshotPayload>("start_screenshot_overlay", { translateAfterOcr });
}

export function getOverlayScreenshot() {
  return tauriInvoke<ScreenshotPayload | null>("get_overlay_screenshot");
}

export function clearOverlayScreenshot() {
  return tauriInvoke<void>("clear_overlay_screenshot");
}

/** 只关闭发起操作的截图会话，避免迟到响应取消较新的截图。 */
export function closeOverlay(sessionId?: string) {
  return tauriInvoke<void>("close_overlay", { sessionId });
}

export function screenshotRegion(bbox: Region) {
  return tauriInvoke<ScreenshotPayload>("screenshot_region", { bbox });
}

/** Runs image OCR and translation with an optional crop and preprocessing profile. */
export function translateImageBase64(
  base64Png: string,
  bbox?: Region,
  preprocessOptions?: ImagePreprocessOptions,
  context: ImageTranslationContext = {},
) {
  return tauriInvoke<TranslationResult>("translate_image_base64", {
    base64Png,
    bbox,
    preprocessOptions,
    ...context,
  });
}

export function translateScreenshotBase64(base64Png: string) {
  return tauriInvoke<TranslationResult>("translate_screenshot_base64", { base64Png });
}

export function translateScreenshotRegion(bbox: Region) {
  return tauriInvoke<TranslationResult>("translate_screenshot_region", { bbox });
}

export function ocrImageRegion(
  base64Png: string,
  bbox: Region,
  preprocessOptions?: ImagePreprocessOptions,
) {
  return tauriInvoke<OcrTextResult>("ocr_image_region", { base64Png, bbox, preprocessOptions });
}

export function ocrScreenshotRegion(bbox: Region) {
  return tauriInvoke<OcrTextResult>("ocr_screenshot_region", { bbox });
}

/** 在指定截图会话内识别选区，省略单次翻译选项时由原生端读取最新偏好。 */
export function ocrOverlaySelection(bbox: Region, translateAfterOcr?: boolean, sessionId?: string) {
  return tauriInvoke<OcrTextResult>("ocr_overlay_selection", { bbox, translateAfterOcr, sessionId });
}

export function translateOverlaySelection(bbox: Region) {
  return tauriInvoke<OverlayTranslationPayload["result"]>("translate_overlay_selection", { bbox });
}

export function translateCurrentSelection() {
  return tauriInvoke<HistoryRecord>("translate_current_selection");
}

export function translateSelection(text: string) {
  return tauriInvoke<HistoryRecord>("translate_selection", { text });
}

/** 带请求编号时返回待确认的译文，旧入口直接返回已保存的记录。 */
export function translateText(sourceText: string, targetLang?: string, sourceLang?: string, context: TextTranslationContext = {}) {
  return tauriInvoke<TranslationResult | HistoryRecord>("translate_text", { sourceText, targetLang, sourceLang, ...context });
}

/** 确认工作区结果并保存历史，省略编号时只同步固钉窗口。 */
export function publishResultSnapshot(snapshot: PinnedResultPayload | TranslationResult, requestId?: string, saveOnly = false) {
  return tauriInvoke<void>("publish_result_snapshot", { snapshot, requestId, saveOnly });
}

export function retranslateResultText(request: TranslationRequest) {
  return tauriInvoke<HistoryRecord>("retranslate_result_text", {
    source: request.source,
    sourceText: request.source_text,
    targetLang: request.target_lang,
  });
}

/** Opens the independent result window with the exact snapshot currently shown in the UI. */
export function pinResultWindow(snapshot?: PinnedResultPayload) {
  return tauriInvoke<void>("pin_result_window", { snapshot });
}

export function unpinResultWindow() {
  return tauriInvoke<void>("unpin_result_window");
}

export function voiceInputSupported() {
  return tauriInvoke<boolean>("voice_input_supported");
}

/** 为原生听写分配本次录音的标识，后续事件和停止命令复用它。 */
export function startVoiceInput(locale: string, sessionId: string) {
  return tauriInvoke<void>("start_voice_input", { locale, sessionId });
}

/** 仅结束调用方启动的录音。 */
export function stopVoiceInput(sessionId: string) {
  return tauriInvoke<VoiceInputResult>("stop_voice_input", { sessionId });
}
