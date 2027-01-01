export type AppConfig = {
  target_lang: string;
  ui: UiConfig;
  hotkeys: HotkeyConfig;
  translator: TranslatorConfig;
  ocr: OcrConfig;
  speech: SpeechConfig;
};

export type UiConfig = {
  theme: string;
  language: string;
  result_panel_dock: string;
  /** Controls whether source text is translated after the debounce window. */
  auto_translate: boolean;
  /** Controls whether closing the native main window exits or hides the application. */
  close_behavior: string;
};

export type HotkeyConfig = {
  screenshot: string;
  selection: string;
};

export type TranslatorConfig = {
  provider: string;
  snaptext_cloud: SnapTextCloudConfig;
  openai_compatible: OpenAiConfig;
  deepl: DeepLConfig;
  google: GoogleConfig;
  local_http: LocalHttpConfig;
};

export type SnapTextCloudConfig = {
  /** 云翻译隐私模式；启用后服务端不会缓存该请求。 */
  privacy_sensitive: boolean;
  endpoint: string;
  device_id: string;
  enabled: boolean;
};

export type OpenAiConfig = {
  base_url: string;
  api_key?: string | null;
  model: string;
};

export type DeepLConfig = {
  api_key?: string | null;
  base_url: string;
};

export type GoogleConfig = {
  api_key?: string | null;
  base_url: string;
};

export type LocalHttpConfig = {
  endpoint: string;
};

export type OcrConfig = {
  /** 本地 Paddle 识别模型所在的目录。 */
  model_dir: string;
  /** 本地模型的 GPU 使用偏好。 */
  use_gpu: boolean;
  /** 是否允许 macOS 在本机识别失败时为本次选区请求云端识别。 */
  cloud_fallback: boolean;
};

/** 用户本机 OpenAI-compatible TTS 服务配置。 */
export type LocalSpeechConfig = {
  /** 完整的 `/v1/audio/speech` HTTP(S) 地址。 */
  endpoint: string;
  /** 可选的本地服务 Bearer token。 */
  api_key?: string | null;
  /** TTS 模型标识。 */
  model: string;
  /** 服务端音色标识。 */
  voice: string;
  /** OpenAI-compatible 音频响应格式。 */
  response_format: "wav" | "mp3";
};

/** Tauri 原生层返回的完整本地音频。 */
export type LocalSpeechAudio = {
  /** Base64 编码的音频响应。 */
  audio_base64: string;
  /** 与请求格式对应的 MIME 类型。 */
  content_type: string;
};

export type SpeechConfig = {
  /** 是否启用朗读。 */
  enabled: boolean;
  /** 系统、SnapText Cloud 或自定义 OpenAI-compatible 朗读来源。 */
  engine: "system" | "snaptext_cloud" | "local_openai_compatible";
  /** 按语言保存的音色标识；不含密钥。 */
  cloud_voice_by_lang: Record<string, string>;
  /** 用户自行配置的 OpenAI-compatible 语音服务。 */
  local_ai: LocalSpeechConfig;
  /** 默认英文口音。 */
  english_accent: string;
  /** 朗读按钮显示的英文口音。 */
  english_accents: string[];
  /** 系统语速或 AI 合成参考语速。 */
  rate: number;
  /** 本地音量，不传给供应商。 */
  volume: number;
};

export type Region = {
  x: number;
  y: number;
  width: number;
  height: number;
};

/** 后端按实际匹配总数校正越界页码。 */
export type Page<T> = {
  /** 当前页的数据。 */
  items: T[];
  /** 全部符合筛选条件的记录数。 */
  total: number;
  /** 从一开始的实际页码。 */
  page: number;
  /** 每页最大记录数。 */
  page_size: number;
};

export type HistoryRecord = {
  /** 随历史恢复的 OCR 行坐标与置信度。 */
  text_lines?: TextLine[];
  id: number;
  created_at: number;
  source: string;
  source_text: string;
  target_lang: string;
  translated_text: string;
  dictionary_entries?: DictionaryEntry[];
};

export type DictionaryEntry = {
  headword: string;
  phonetic?: string | null;
  audio_url?: string | null;
  part_of_speech: string;
  translations?: string[];
  definitions?: string[];
  source: string;
};

/** 词典收录、选词和手动编辑共用的内容。 */
export type VocabularyDraft = {
  /** 保留首次输入的拼写。 */
  word: string;
  /** 确认过的具体语言。 */
  language: string;
  /** 多个词典来源、词性、音标和发音。 */
  dictionary_entries: DictionaryEntry[];
  /** 用户填写的释义。 */
  definition: string;
  /** 用户笔记。 */
  notes: string;
};

export type VocabularyEntry = VocabularyDraft & {
  /** 持久化后的主键。 */
  id: number;
  /** 掌握状态与释义编辑独立更新。 */
  mastered: boolean;
  /** 首次添加时间。 */
  created_at: number;
  /** 更新时间，也是编辑时检查的版本号。 */
  updated_at: number;
};

export type VocabularyKey = {
  /** 词典中的原始词头。 */
  word: string;
  /** 无法判断语言时只查拼写。 */
  language?: string;
};

export type VocabularyUpdate = {
  /** 只改变学习状态。 */
  kind: "mastery";
  /** 期望的最终状态。 */
  mastered: boolean;
} | {
  /** 完整编辑。 */
  kind: "edit";
  /** 用户确认的词条。 */
  draft: VocabularyDraft;
  /** 开始编辑时的版本。 */
  updated_at: number;
  /** 经确认的合并目标。 */
  merge_with?: number;
};

export type VocabularyChange = {
  /** 保存完成、同名待确认或原记录已更新。 */
  status: "saved" | "conflict" | "stale";
  /** 保存结果或导致冲突的条目。 */
  entry: VocabularyEntry;
};

export type SelectionFailurePayload = {
  message: string;
};

export type SelectionTextPayload = {
  text: string;
  app_bundle_id?: string | null;
};

/** 跟随全局设置或只为本次操作指定行为。 */
export type OcrMode = "follow" | "only" | "translate";

export type ScreenshotPayload = {
  /** 截图入口传给选区的一次性选择。 */
  translate_after_ocr?: boolean;
  /** 本次截图的原生会话标识；旧版本或预览数据可能没有此字段。 */
  session_id?: string;
  meta: ScreenshotMeta;
  base64_png: string;
};

export type ScreenshotMeta = {
  width: number;
  height: number;
  path?: string | null;
};

export type TranslationResult = {
  source: string;
  source_text: string;
  translated_text: string;
  target_lang: string;
  text_lines: TextLine[];
  dictionary_entries?: DictionaryEntry[];
};

export type OcrTextResult = {
  source_text: string;
  text_lines: TextLine[];
};

export type TextLine = {
  text: string;
  bbox: BBox;
  confidence: number;
};

export type BBox = {
  x: number;
  y: number;
  width: number;
  height: number;
};

export type OverlayTranslationPayload = {
  result: TranslationResult;
  region: Region;
};

/** 一次原生截图 OCR 开始或失败时的会话状态。 */
export type OverlayOcrStatusPayload = {
  /** 截图开始时用户指定的模式，失败时供重试使用。 */
  mode_override?: boolean | null;
  /** 截图创建时分配的唯一会话标识。 */
  session_id: string;
  /** 选中的截图区域，使用物理像素。 */
  region: Region;
  /** OCR 失败时提供的错误详情。 */
  message?: string;
};

export type OverlayOcrPayload = {
  /** 与开始事件对应的截图会话标识。 */
  session_id: string;
  /** 识别出的文字、行坐标及置信度。 */
  result: OcrTextResult;
  /** Whether the overlay action should continue into translation. */
  translate_after_ocr: boolean;
  /** null 表示按设置检查，缺少字段时兼容旧版原生事件。 */
  mode_override?: boolean | null;
  /** 选中的截图区域，使用物理像素。 */
  region: Region;
};

export type PinnedResultPayload = {
  /** 与当前原文一致的识别行。 */
  text_lines?: TextLine[];
  /** Source kind serialized by the native result snapshot. */
  source: string;
  /** Source or OCR text shown in the result window. */
  source_text: string;
  /** Translated output shown in the result window. */
  translated_text: string;
  /** Target language used for the output. */
  target_lang: string;
  /** Optional dictionary entries attached to the result. */
  dictionary_entries?: DictionaryEntry[];
};

/** Options applied to a user-provided image before OCR. */
export type ImagePreprocessOptions = {
  /** Multiplicative resize applied after rotation. */
  scale: number;
  /** Converts the image to grayscale before OCR. */
  grayscale: boolean;
  /** Contrast multiplier where 1 keeps the original contrast. */
  contrast: number;
  /** Applies a local unsharp mask after resizing to clarify glyph edges. */
  sharpen: boolean;
  /** Clockwise rotation in degrees; supported values are 0, 90, 180, and 270. */
  rotation: 0 | 90 | 180 | 270;
};

export type TranslationRequest = {
  source: string;
  source_text: string;
  target_lang?: string;
};

export type VoiceInputResult = {
  /** 结束录音时原生识别器返回的完整文本。 */
  text: string;
};

export type VoiceInputPartialPayload = {
  /** 产生此回调的原生听写会话。 */
  session_id: string;
  /** 识别器目前给出的完整转写。 */
  text: string;
  /** 当前转写是否已经确认。 */
  final_result: boolean;
};

export type WindowKind = "main" | "overlay" | "result";

export type WorkspaceSnapshot = {
  /** Latest translated text shown in the result panel. */
  result: string;
  /** Source text associated with the latest result. */
  sourceText: string;
  /** Source kind used for history and result-window labels. */
  sourceKind: string;
  /** Target language associated with the latest result. */
  targetLang: string;
  /** Dictionary entries associated with the latest result. */
  dictionaryEntries: DictionaryEntry[];
  /** OCR text boxes and confidence values for the source text. */
  textLines: TextLine[];
  /** 识别时的原文，用于校对后判断行坐标是否仍能复用。 */
  ocrOriginal?: string;
  /** 控制校对提示的显示，发送权限由工作区单独维护。 */
  requiresReview: boolean;
};

/** 文本翻译附带的来源、OCR 复核信息和前端任务身份。 */
export type TextTranslationContext = {
  /** 原始内容来自文本、划词、截图或导入图片。 */
  source?: string;
  /** 与原文匹配的 OCR 行坐标和置信度。 */
  textLines?: TextLine[];
  /** 标识需要工作区确认后才写历史并发布的请求。 */
  requestId?: string;
};

/** 图片翻译显式采用当前工作区语言和任务身份。 */
export type ImageTranslationContext = {
  /** 当前选择的目标语言，包括自动模式。 */
  targetLang?: string;
  /** 用户明确选择的源语言；自动时省略。 */
  sourceLang?: string;
  /** 标识需要工作区确认后才写历史并发布的请求。 */
  requestId?: string;
};
