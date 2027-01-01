import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from "react";
import type { HistoryRecord, OcrMode, PinnedResultPayload, TextLine, TranslationRequest, WorkspaceSnapshot } from "@/lib/types";
import {
  AUTO_SOURCE_LANG,
  AUTO_TARGET_LANG,
  normalizeTargetLang,
} from "@/lib/language";

export type AppToast = {
  /** 提示的唯一标识，用于独立关闭。 */
  id: string;
  /** 提示标题。 */
  title: string;
  /** 可选的详细说明。 */
  description?: string;
  /** 提示的视觉状态。 */
  variant: "default" | "success" | "destructive";
};

/** 听写草稿与截图、划词、普通翻译共用同一个工作区，任何新任务都会使它失效。 */
export type DictationDraft = {
  /** 同时传给原生录音和转写事件的唯一标识。 */
  sessionId: string;
  /** 判断录音是否仍拥有当前输入框。 */
  isCurrent: () => boolean;
  /** 用本次完整转写更新原文，不触发翻译。 */
  update: (transcript: string) => void;
  /** 完成后返回是否写入了新文字，原生听写失败时传 null 保留草稿供手动校对。 */
  finish: (transcript: string | null) => boolean;
};

/** 识别失败后保留重试入口与该次明确选择。 */
type OcrFailure = {
  /** 决定重新识别原图还是重新框选。 */
  source: "image" | "screenshot";
  /** 当前单次操作的模式。 */
  mode: OcrMode;
  /** 原生识别失败的具体原因。 */
  message: string;
};

type WorkspaceState = {
  /** 当前内容的翻译模式，独立于校对提示。 */
  translationMode: OcrMode;
  /** 原生划词或 OCR 成功后在工作台直接消费的请求代次。 */
  immediateTranslationId: number | null;
  /** 当前识别失败的重试信息。 */
  ocrFailure: OcrFailure | null;
  /** 保存同一次识别的失败反馈。 */
  setOcrFailure: (failure: OcrFailure | null) => void;
  /** 以识别阶段抢占工作区，期间保留上一份原文和翻译模式。 */
  beginOcr: () => number;
  /** 当前原文、译文和 OCR 复核信息。 */
  snapshot: WorkspaceSnapshot;
  /** 输入框中正在编辑的原文。 */
  textInput: string;
  /** 是否正在执行 OCR 识别。 */
  ocrLoading: boolean;
  /** 当前选择的源语言。 */
  sourceLang: string;
  /** 当前选择的目标语言。 */
  targetLang: string;
  /** 当前请求是否正在翻译。 */
  translating: boolean;
  /** 结果窗口是否已固钉。 */
  pinned: boolean;
  /** 最近一次结果对应的翻译来源和原文。 */
  lastRequest: TranslationRequest | null;
  /** 工作区当前状态文案。 */
  status: string;
  /** 当前可见的操作提示。 */
  toasts: AppToast[];
  /** 更新工作区状态文案。 */
  setStatus: (status: string) => void;
  /** 展示可自动消失的操作提示。 */
  showToast: (title: string, description?: string, variant?: AppToast["variant"]) => void;
  /** 将错误详细信息展示为失败提示。 */
  showError: (message: string, title?: string) => void;
  /** 按标识关闭一条操作提示。 */
  dismissToast: (id: string) => void;
  /** 更新原文，实际变化时使旧翻译失效。 */
  setTextInput: (value: string) => void;
  /** 暂停原文的自动翻译，开始接收一次听写的中间结果。 */
  beginDictation: () => DictationDraft;
  /** 更新源语言，实际变化时使旧翻译失效。 */
  setSourceLang: (value: string) => void;
  /** 更新规范化后的目标语言，实际变化时使旧翻译失效。 */
  setTargetLang: (value: string) => void;
  /** 开始新的翻译并使主页面和原生事件的先前请求失效。 */
  beginTranslation: () => number;
  /** 尚待自动翻译的输入代次，任务开始或取消后清空，跨页面保留。 */
  autoTranslationId: number | null;
  /** 重新开启自动翻译时允许处理当前输入。 */
  requestAutoTranslation: () => void;
  /** 判断返回结果是否仍属于当前输入与语言设置。 */
  isTranslationCurrent: (id: number) => boolean;
  /** 仅允许当前请求结束自己的加载状态。 */
  finishTranslation: (id: number) => void;
  /** 编辑或切换内容时使所有待处理翻译失效。 */
  cancelTranslation: () => number;
  /** 更新结果窗口固钉状态。 */
  setPinned: (value: boolean) => void;
  /** 写入新的 OCR 或划词原文并保留可选复核信息。 */
  setOcrTextInput: (sourceText: string, source: string, textLines?: TextLine[], mode?: OcrMode, translateNow?: boolean) => void;
  /** 从历史记录恢复完整结果。 */
  setResultFromHistory: (record: HistoryRecord) => void;
  /** 仅替换右侧译文，保留输入框内容。 */
  setTranslationResultOnly: (result: PinnedResultPayload) => void;
  /** 整体替换当前原文、译文和元信息。 */
  setResultSnapshot: (result: PinnedResultPayload) => void;
  /** 交换两侧文字并更新结果语言。 */
  swapTextPanels: (next: {
    /** 交换后放入输入框的原文。 */
    sourceText: string;
    /** 交换后放入译文面板的文字。 */
    translatedText: string;
    /** 交换后译文对应的语言。 */
    targetLang: string;
  }) => void;
  /** 清除结果和最近请求，保留输入框内容。 */
  clearTranslation: () => void;
  /** 清空两侧文本，保留语言和固钉状态。 */
  clearTextPanels: () => void;
  /** 清空文本、结果和固钉状态。 */
  clearResult: () => void;
};

const WorkspaceStateContext = createContext<WorkspaceState | null>(null);

const emptySnapshot: WorkspaceSnapshot = {
  result: "",
  sourceText: "",
  sourceKind: "",
  targetLang: "",
  dictionaryEntries: [],
  textLines: [],
  requiresReview: false,
};

/** 在页面与原生事件间共享输入、结果及翻译请求所有权。 */
export function WorkspaceStateProvider({ children }: {
  /** 共享工作区状态的子组件。 */
  children: ReactNode;
}) {
  const value = useWorkspaceController();
  return <WorkspaceStateContext.Provider value={value}>{children}</WorkspaceStateContext.Provider>;
}

/** 在工作区容器中维护输入、翻译结果和异步任务，路由切换时保留同一个实例。 */
export function useWorkspaceController(): WorkspaceState {
  const [snapshot, setSnapshot] = useState<WorkspaceSnapshot>(emptySnapshot);
  const [textInput, setTextInputState] = useState("");
  const [ocrLoading, setOcrLoading] = useState(false);
  const [sourceLang, setSourceLangState] = useState(AUTO_SOURCE_LANG);
  const [targetLang, setTargetLangState] = useState(AUTO_TARGET_LANG);
  const [translating, setTranslating] = useState(false);
  const [pinned, setPinned] = useState(false);
  const [lastRequest, setLastRequest] = useState<TranslationRequest | null>(null);
  const [status, setStatus] = useState("就绪");
  const [toasts, setToasts] = useState<AppToast[]>([]);
  const translationEpochRef = useRef(0);
  const [translationMode, setTranslationMode] = useState<OcrMode>("follow");
  const [immediateTranslationId, setImmediateTranslationId] = useState<number | null>(null);
  const [ocrFailure, setOcrFailure] = useState<OcrFailure | null>(null);
  const [autoTranslationId, setAutoTranslationId] = useState<number | null>(null);
  // 同步保存输入与语言，支持同一渲染周期内判断值是否实际变化。
  const currentInputRef = useRef({
    /** 当前输入框原文。 */
    text: textInput,
    /** 在下一次渲染前同步拦截编辑、听写和开关引起的排队。 */
    mode: translationMode,
    /** 当前源语言。 */
    sourceLang,
    /** 当前规范化目标语言。 */
    targetLang,
  });
  currentInputRef.current = { text: textInput, mode: translationMode, sourceLang, targetLang };

  /** 更换内容时同步更新模式，防止同一事件循环中的旧闭包重新排队。 */
  const setMode = useCallback((mode: OcrMode) => {
    currentInputRef.current.mode = mode;
    setTranslationMode(mode);
  }, []);

  /** 同步抢占请求所有权，避免旧请求在 React 下一次渲染前写入。 */
  const beginTranslation = useCallback(() => {
    const id = ++translationEpochRef.current;
    setAutoTranslationId(null);
    setImmediateTranslationId(null);
    setOcrFailure(null);
    setOcrLoading(false);
    setTranslating(true);
    return id;
  }, []);

  /** 记录待翻译的输入，页面挂载本身不会使已取消的请求重新排队。 */
  const requestAutoTranslation = useCallback(() => {
    const { mode, text } = currentInputRef.current;
    if (mode !== "only" && text.trim()) setAutoTranslationId(translationEpochRef.current);
  }, []);

  /** 校验成功、失败和 finally 回调的请求代次。 */
  const isTranslationCurrent = useCallback((id: number) => id === translationEpochRef.current, []);

  /** 旧请求结束时不能停止新请求的加载提示。 */
  const finishTranslation = useCallback((id: number) => {
    if (id === translationEpochRef.current) {
      setTranslating(false);
      setOcrLoading(false);
    }
  }, []);

  /** 内容被用户修改或替换后，旧翻译的结果和错误均不再有效。 */
  const cancelTranslation = useCallback(() => {
    translationEpochRef.current += 1;
    setAutoTranslationId(null);
    setImmediateTranslationId(null);
    setOcrFailure(null);
    setOcrLoading(false);
    setTranslating(false);
    return translationEpochRef.current;
  }, []);

  /** OCR 和翻译共享过期检查，分别显示两栏的忙碌状态。 */
  const beginOcr = useCallback(() => {
    cancelTranslation();
    setOcrLoading(true);
    return translationEpochRef.current;
  }, [cancelTranslation]);

  /** 按唯一标识移除指定提示。 */
  const dismissToast = useCallback((id: string) => {
    setToasts((current) => current.filter((toast) => toast.id !== id));
  }, []);

  /** 合并重复提示并在展示五秒后自动关闭。 */
  const showToast = useCallback((title: string, description?: string, variant: AppToast["variant"] = "default") => {
    const id = crypto.randomUUID();
    setToasts((current) => {
      const nextToast = { id, title, description, variant };
      const deduped = current.filter((toast) => toast.title !== title || toast.description !== description);
      return [...deduped.slice(-1), nextToast];
    });
    window.setTimeout(() => dismissToast(id), 5000);
  }, [dismissToast]);

  /** 将错误详情放入失败提示，避免占用紧凑状态栏。 */
  const showError = useCallback((message: string, title = "") => {
    // 默认错误标题由主窗口按当前界面语言显示。
    showToast(title, message, "destructive");
  }, [showToast]);

  /** 键盘编辑和听写采用相同的校对规则，原文改变后仍保留 OCR 来源与参考行。 */
  const clearEditedResult = useCallback((editedText?: string) => {
    setLastRequest(null);
    setSnapshot((current) => {
      if (editedText !== undefined && !editedText.trim()) return emptySnapshot;
      // 校对需要原有 OCR 行。编辑后仍可查看，坐标匹配由 translationContext 判断。
      return {
        ...current,
        result: "",
        targetLang: "",
        dictionaryEntries: [],
        requiresReview: editedText === undefined && current.requiresReview,
      };
    });
  }, []);

  /** 用户修改原文或语言后立即废弃旧请求，按最新输入重新排队。 */
  const invalidateTranslation = useCallback((editedText?: string) => {
    cancelTranslation();
    requestAutoTranslation();
    clearEditedResult(editedText);
  }, [cancelTranslation, clearEditedResult, requestAutoTranslation]);

  /** 修改源语言时立即废弃使用旧设置的翻译请求。 */
  const setSourceLang = useCallback((value: string) => {
    if (value === currentInputRef.current.sourceLang) return;
    currentInputRef.current.sourceLang = value;
    invalidateTranslation();
    setSourceLangState(value);
  }, [invalidateTranslation]);

  /** 规范化目标语言，并使使用旧目标语言的响应失效。 */
  const setTargetLang = useCallback((value: string) => {
    const normalized = normalizeTargetLang(value);
    if (normalized === currentInputRef.current.targetLang) return;
    currentInputRef.current.targetLang = normalized;
    invalidateTranslation();
    setTargetLangState(normalized);
  }, [invalidateTranslation]);

  /** 编辑原文时取消旧翻译，同时按需保留 OCR 复核坐标。 */
  const setTextInput = useCallback((value: string) => {
    if (value === currentInputRef.current.text) return;
    currentInputRef.current.text = value;
    if (!value.trim()) setMode("follow");
    invalidateTranslation(value);
    setTextInputState(value);
  }, [invalidateTranslation, setMode]);

  /** 一次听写只在停止后排队翻译。编辑、清空、切换语言和原生任务同步废弃旧草稿。 */
  const beginDictation = useCallback((): DictationDraft => {
    const hadPendingInput = autoTranslationId !== null && isTranslationCurrent(autoTranslationId);
    cancelTranslation();
    const id = translationEpochRef.current;
    const baseText = currentInputRef.current.text;

    /** 识别器每次给出整段文字，始终与录音开始前的原文拼接一次。 */
    function update(transcript: string) {
      if (!isTranslationCurrent(id) || !transcript.trim()) return;
      const value = appendRecognizedText(baseText, transcript.trim());
      if (value === currentInputRef.current.text) return;
      currentInputRef.current.text = value;
      setTextInputState(value);
      clearEditedResult(value);
    }

    return {
      sessionId: crypto.randomUUID(),
      isCurrent: () => isTranslationCurrent(id),
      update,
      /** 空录音只恢复之前等待翻译的输入，避免重新提交已取消或已翻译的内容。 */
      finish(transcript) {
        if (!isTranslationCurrent(id)) return false;
        if (transcript !== null) update(transcript);
        const changed = currentInputRef.current.text !== baseText;
        cancelTranslation();
        const shouldTranslate = changed ? transcript !== null : hadPendingInput;
        if (shouldTranslate) requestAutoTranslation();
        return changed;
      },
    };
  }, [autoTranslationId, cancelTranslation, clearEditedResult, isTranslationCurrent, requestAutoTranslation]);

  /** 已确认的译文终止仅识别模式，并保留校对参考行供工作台继续查看。 */
  const setTranslationResultOnly = useCallback((result: PinnedResultPayload) => {
    cancelTranslation();
    setMode("follow");
    setSnapshot((current) => {
      const keepReference = current.ocrOriginal !== undefined && current.sourceKind === result.source;
      return {
        result: result.translated_text,
        sourceText: result.source_text,
        sourceKind: result.source,
        targetLang: result.target_lang,
        dictionaryEntries: result.dictionary_entries ?? [],
        textLines: keepReference ? current.textLines : result.text_lines ?? [],
        ocrOriginal: keepReference ? current.ocrOriginal : undefined,
        requiresReview: false,
      };
    });
    setLastRequest({ source: result.source, source_text: result.source_text });
  }, [cancelTranslation, setMode]);

  /** 原子替换完整结果，直接打开已保存的译文不触发自动翻译。 */
  const setResultSnapshot = useCallback((result: PinnedResultPayload) => {
    cancelTranslation();
    setMode("follow");
    setSnapshot({
      result: result.translated_text,
      sourceText: result.source_text,
      sourceKind: result.source,
      targetLang: result.target_lang,
      dictionaryEntries: result.dictionary_entries ?? [],
      textLines: result.text_lines ?? [],
      ocrOriginal: result.text_lines?.length ? result.source_text : undefined,
      requiresReview: false,
    });
    currentInputRef.current.text = result.source_text;
    setTextInputState(result.source_text);
    setLastRequest({ source: result.source, source_text: result.source_text });
  }, [cancelTranslation, setMode]);

  /** 收到 OCR 或划词结果后先提交原文，再由工作台消费同一代次的翻译。 */
  const setOcrTextInput = useCallback((
    sourceText: string,
    source: string,
    textLines: TextLine[] = [],
    mode: OcrMode = "follow",
    translateNow = false,
  ) => {
    cancelTranslation();
    setMode(mode);
    currentInputRef.current.text = sourceText;
    setTextInputState(sourceText);
    setSnapshot({
      ...emptySnapshot,
      sourceText,
      sourceKind: source,
      textLines,
      ocrOriginal: textLines.length ? sourceText : undefined,
      requiresReview: mode === "only" && (source === "image" || source === "screenshot"),
    });
    setLastRequest({ source, source_text: sourceText });
    if (translateNow && mode !== "only") setImmediateTranslationId(translationEpochRef.current);
  }, [cancelTranslation, setMode]);

  /** 历史或收藏恢复实际目标语言，纯原文收藏进入手动等待。 */
  const setResultFromHistory = useCallback((record: HistoryRecord) => {
    const target = normalizeTargetLang(record.target_lang?.trim() || AUTO_TARGET_LANG);
    currentInputRef.current.sourceLang = AUTO_SOURCE_LANG;
    currentInputRef.current.targetLang = target;
    setSourceLangState(AUTO_SOURCE_LANG);
    setTargetLangState(target);
    if (!record.translated_text) {
      setOcrTextInput(record.source_text, record.source, record.text_lines, "only");
      return;
    }
    setResultSnapshot({ ...record, target_lang: target });
  }, [setOcrTextInput, setResultSnapshot]);

  /** 交换两侧文字并取消尚未返回的翻译。 */
  const swapTextPanels = useCallback(
    (next: {
      /** 交换后放入输入框的原文。 */
      sourceText: string;
      /** 交换后放入译文面板的文字。 */
      translatedText: string;
      /** 交换后译文对应的语言。 */
      targetLang: string;
    }) => {
      cancelTranslation();
      setMode("follow");
      // Swap is a local panel operation; do not create a history request or retranslate immediately.
      currentInputRef.current.text = next.sourceText;
      setTextInputState(next.sourceText);
      setSnapshot({
        result: next.translatedText,
        sourceText: next.sourceText,
        sourceKind: "text",
        targetLang: next.targetLang,
        dictionaryEntries: [],
        textLines: [],
        requiresReview: false,
      });
      setLastRequest(null);
    },
    [cancelTranslation, setMode],
  );

  /** 清除结果时禁止先前请求再次填回内容。 */
  const clearTranslation = useCallback(() => {
    cancelTranslation();
    setSnapshot(emptySnapshot);
    setLastRequest(null);
  }, [cancelTranslation]);

  /** 清空两侧内容并取消旧请求，保留语言设置和固钉状态。 */
  const clearTextPanels = useCallback(() => {
    cancelTranslation();
    // 首页清空只处理两侧文本内容，不改变目标语言、历史记录或固钉窗口状态。
    setSnapshot(emptySnapshot);
    setMode("follow");
    currentInputRef.current.text = "";
    setTextInputState("");
    setLastRequest(null);
  }, [cancelTranslation, setMode]);

  /** 重置整个工作区，并使当前翻译失效。 */
  const clearResult = useCallback(() => {
    cancelTranslation();
    setSnapshot(emptySnapshot);
    setMode("follow");
    currentInputRef.current.text = "";
    setTextInputState("");
    setLastRequest(null);
    setPinned(false);
  }, [cancelTranslation, setMode]);

  return useMemo<WorkspaceState>(
    () => ({
      snapshot,
      textInput,
      ocrLoading,
      sourceLang,
      targetLang,
      translating,
      pinned,
      lastRequest,
      status,
      toasts,
      setStatus,
      showToast,
      showError,
      dismissToast,
      setTextInput,
      beginDictation,
      setOcrFailure,
      setSourceLang,
      setTargetLang,
      beginTranslation,
      beginOcr,
      translationMode,
      ocrFailure,
      immediateTranslationId,
      autoTranslationId,
      requestAutoTranslation,
      isTranslationCurrent,
      finishTranslation,
      cancelTranslation,
      setPinned,
      setOcrTextInput,
      setResultSnapshot,
      setTranslationResultOnly,
      swapTextPanels,
      setResultFromHistory,
      clearTranslation,
      clearTextPanels,
      clearResult,
    }),
    [
      beginDictation,
      beginTranslation,
      beginOcr,
      translationMode,
      ocrFailure,
      immediateTranslationId,
      autoTranslationId,
      requestAutoTranslation,
      isTranslationCurrent,
      finishTranslation,
      cancelTranslation,
      setSourceLang,
      setTargetLang,
      clearTextPanels,
      clearResult,
      clearTranslation,
      lastRequest,
      ocrLoading,
      pinned,
      dismissToast,
      setOcrTextInput,
      setTextInput,
      setResultFromHistory,
      setTranslationResultOnly,
      setResultSnapshot,
      swapTextPanels,
      showToast,
      showError,
      snapshot,
      sourceLang,
      status,
      targetLang,
      textInput,
      translating,
      toasts,
    ],
  );
}

/** 保留听写前的内容，根据中英文和标点决定两段文字之间是否需要空格。 */
function appendRecognizedText(baseText: string, transcript: string) {
  const prefix = baseText.trimEnd();
  if (!prefix) return transcript;
  const joinDirectly = (/[\u3400-\u9fff]$/u.test(prefix) && /^[\u3400-\u9fff]/u.test(transcript))
    || /[\s([{（《「『]$/u.test(prefix) || /^[,，.。!?！？;；:：)\]}）〉」』]/u.test(transcript);
  return prefix + (joinDirectly ? "" : " ") + transcript;
}

/** 从应用容器中读取唯一的工作区状态。 */
export function useWorkspaceState() {
  const value = useContext(WorkspaceStateContext);
  if (!value) {
    throw new Error("useWorkspaceState must be used within WorkspaceStateProvider");
  }
  return value;
}
