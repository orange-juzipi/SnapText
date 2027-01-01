import * as Popover from "@radix-ui/react-popover";
import { useEffect, useMemo, useRef, useState } from "react";
import type * as React from "react";
import {
  ArrowLeftRight,
  Cloud,
  CornerDownLeft,
  ChevronDown,
  Copy,
  Crosshair,
  ImagePlus,
  LoaderCircle,
  Mic,
  MoreHorizontal,
  Pin,
  RefreshCw,
  Volume2,
  X,
} from "lucide-react";
import { pinyin } from "pinyin-pro";
import {
  startScreenshotOverlay,
  ocrImageRegion,
  startVoiceInput as startNativeVoiceInput,
  stopVoiceInput as stopNativeVoiceInput,
  unpinResultWindow,
  voiceInputSupported,
  events,
} from "@/lib/api";
import { translatorProviderDetailLabel } from "@/lib/format";
import { labelsForLanguage, type Labels } from "@/lib/labels";
import {
  AUTO_SOURCE_LANG,
  detectSourceLang,
  normalizeTargetLang,
  resolveSourceLang,
  resolveSourceSpeechLang,
  resolveTargetLang,
} from "@/lib/language";
import { ocrLineSelectionRange } from "@/lib/ocr-session";
import { errorMessage } from "@/lib/errors";
import { boxFromPoints, cropSelectionStyle, selectionToRegion } from "@/lib/selection";
import { isSpeechSupported, speakText, stopSpeech } from "@/lib/speech";
import {
  useConfigQuery,
  usePinResultMutation,
  useTranslateTextMutation,
  useUpdateConfigMutation,
} from "@/lib/queries";
import { copyText, desktopPlatform, tauriListen } from "@/lib/tauri";
import type {
  ImagePreprocessOptions,
  OcrMode,
  Region,
  VoiceInputPartialPayload,
} from "@/lib/types";
import { useConfirmTranslation } from "@/app/history-writer";
import { ocrOverride, runTranslationTask, scheduleImmediateTranslation, shouldTranslateOcr, translationContext } from "@/lib/translation-task";
import { useWorkspaceState, type DictationDraft } from "@/app/workspace-state";
import { ProviderDialog } from "@/components/provider-settings";
import { mergeProviderConfig, sanitizeProviderConfig } from "@/lib/translation-provider";
import { AddWordButton } from "@/components/vocabulary-editor";
import { selectedLanguage, wordDraft } from "@/lib/vocabulary";
import { FavoriteButton } from "@/components/library-actions";
import { favoriteSnapshot, useFavoriteStates, workspaceResult } from "@/lib/library";
import { DictionaryPanel } from "@/components/dictionary-panel";
import { ImageAttachment, ImagePickerButton, OcrAction, type ImageInput } from "@/components/image-import";
import { Switch } from "@/components/ui/switch";
import { LanguageCombobox } from "@/components/language-combobox";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Select } from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

type SpeechAccent = "american" | "british";

type VoiceSession = {
  /** 记录本次听写拥有的原文及会话标识。 */
  draft: DictationDraft;
  /** 离开页面时可能仍在等待麦克风授权，成功启动后再释放录音。 */
  started: Promise<void>;
};

/** 拖动过程只记录相对位置，取消时仍显示上次确认的原图选区。 */
type ImageCropDrag = {
  /** 正在裁剪的指针，忽略其他手指或鼠标的事件。 */
  pointerId: number;
  /** 起点在可见图片宽度中的比例。 */
  startX: number;
  /** 起点在可见图片高度中的比例。 */
  startY: number;
  /** 当前指针在图片宽度中的比例。 */
  endX: number;
  /** 当前指针在图片高度中的比例。 */
  endY: number;
};

const DEFAULT_IMAGE_PREPROCESS: ImagePreprocessOptions = {
  scale: 1,
  grayscale: false,
  contrast: 1,
  sharpen: false,
  rotation: 0,
};
// Keep the existing conservative threshold while bounding the review surface so every
// suspicious line remains available without pushing the source text out of view.
const LOW_CONFIDENCE_THRESHOLD = 0.85;
const AUTO_TRANSLATE_DEBOUNCE_MS = 500;

/** 工作台统一调度文字、图片、截图识别和语音输入。 */
export function WorkspacePage() {
  const usesCloudOcr = desktopPlatform() !== "macos";
  const configQuery = useConfigQuery();
  const cloudFallback = !usesCloudOcr && configQuery.data?.ocr.cloud_fallback === true;
  const labels = labelsForLanguage(configQuery.data?.ui.language);
  const workspace = useWorkspaceState();
  const confirmTranslation = useConfirmTranslation();

  const translateTextMutation = useTranslateTextMutation();
  const updateConfigMutation = useUpdateConfigMutation();
  const pinMutation = usePinResultMutation();
  const [speechPreparing, setSpeechPreparing] = useState(false);
  const [activeSpeechKey, setActiveSpeechKey] = useState<string | null>(null);
  const [voiceInputAvailable, setVoiceInputAvailable] = useState(false);
  const [voicePhase, setVoicePhase] = useState<"idle" | "starting" | "listening" | "stopping">("idle");
  const voiceInputActive = voicePhase === "listening";
  const [providerDialogOpen, setProviderDialogOpen] = useState(false);
  const [providerSaveError, setProviderSaveError] = useState("");
  const [imageInput, setImageInput] = useState<ImageInput | null>(null);
  const [imageCrop, setImageCrop] = useState<Region | null>(null);
  const [imageCropDrag, setImageCropDrag] = useState<ImageCropDrag | null>(null);
  const imageCropSelection = imageCropDrag
    ? cropSelectionStyle(
        boxFromPoints(imageCropDrag.startX, imageCropDrag.startY, imageCropDrag.endX, imageCropDrag.endY),
        { width: 1, height: 1 },
      )
    : imageCrop && imageInput && cropSelectionStyle(imageCrop, imageInput);
  const [imagePreprocess, updateImagePreprocess] = useState<ImagePreprocessOptions>(DEFAULT_IMAGE_PREPROCESS);
  const [imageViewerOpen, setImageViewerOpen] = useState(false);
  const [imageSettingsOpen, setImageSettingsOpen] = useState(false);
  const [ocrReviewOpen, setOcrReviewOpen] = useState(false);
  const [lastFailure, setLastFailure] = useState<{
    /** 失败请求的工作区编号，用来识别内容相同的后续任务。 */
    runId: number;
    /** 与本次重试操作对应的错误提示。 */
    message: string;
  } | null>(null);
  // 划词、截图或历史记录可用相同原文替换当前任务，旧任务的重试操作随之失效。
  const ocrFailure = workspace.ocrFailure;
  const failedTranslation = lastFailure && workspace.isTranslationCurrent(lastFailure.runId) ? lastFailure : null;
  const [draggingFile, setDraggingFile] = useState(false);
  const imageLoadIdRef = useRef(0);
  // 文件读取可能跨越设置更改，粘贴处理前再核对一次当前选项。
  const configRef = useRef(configQuery.data);
  configRef.current = configQuery.data;
  const [sourceSelection, setSourceSelection] = useState("");
  const [resultSelection, setResultSelection] = useState("");
  const sourceTextareaRef = useRef<HTMLTextAreaElement | null>(null);
  // 普通关闭时返回校对按钮，选择某行后则把键盘交给原文编辑器。
  const reviewReturnFocusRef = useRef<HTMLButtonElement | HTMLTextAreaElement | null>(null);
  const voiceSessionRef = useRef<VoiceSession | null>(null);
  // 防抖完成后仅保留待翻译的代次，真正执行时读取当时的原文和语言。
  const [debouncedTranslationId, setDebouncedTranslationId] = useState<number | null>(null);
  const mountedRef = useRef(false);
  const translationRunIdRef = useRef(0);
  // 取消或被新任务替换时立即释放图片操作，迟到的请求不能改变新任务的按钮。
  const imageProcessing = workspace.ocrLoading && workspace.isTranslationCurrent(translationRunIdRef.current);
  const detectedSourceLang = detectSourceLang(workspace.textInput);
  const sourceSpeechLang = resolveSourceSpeechLang(workspace.textInput, workspace.sourceLang);
  const speechReady =
    Boolean(configQuery.data) && isSpeechSupported(configQuery.data?.speech);
  const hasSourceText = Boolean(workspace.textInput.trim());
  const hasTranslationText = Boolean(workspace.snapshot.result.trim());
  const currentResult = workspaceResult(workspace.snapshot, workspace.textInput);
  const original = favoriteSnapshot(currentResult, true);
  const favoriteStates = useFavoriteStates(hasSourceText ? hasTranslationText ? [original, currentResult] : [original] : []);
  const sourceCharacterCount = useMemo(
    () => Array.from(workspace.textInput.replace(/\s/g, "")).length,
    [workspace.textInput],
  );
  const lowConfidenceLines = useMemo(
    () => workspace.snapshot.textLines
      .map((line, index) => ({ line, index }))
      .filter(({ line }) =>
        line.text.trim().length > 0 &&
        Number.isFinite(line.confidence) &&
        line.confidence < LOW_CONFIDENCE_THRESHOLD,
      ),
    [workspace.snapshot.textLines],
  );
  const isOcrTextEdited = Boolean(
    workspace.snapshot.textLines.length > 0 && (workspace.snapshot.ocrOriginal ?? workspace.snapshot.sourceText) !== workspace.textInput,
  );
  const canSwapTranslation = Boolean(
    workspace.textInput.trim() &&
      workspace.snapshot.result.trim() &&
      !workspace.ocrLoading &&
      !workspace.translating,
  );
  // 配置尚未加载时允许手动操作，等确认开启自动翻译后才能发送输入内容。
  const autoTranslateEnabled = configQuery.data?.ui.auto_translate === true;
  const canAutoTranslate = autoTranslateEnabled && voicePhase === "idle"
    && hasSourceText && !hasTranslationText && workspace.translationMode !== "only";
  const showTranslateButton = !autoTranslateEnabled || workspace.translationMode === "only"
    || (hasSourceText && !hasTranslationText && !workspace.translating && !workspace.ocrLoading
      && workspace.autoTranslationId === null && workspace.immediateTranslationId === null);
  const imageProcessLabel = autoTranslateEnabled
    ? usesCloudOcr ? labels.cloudImageTranslate : cloudFallback ? labels.fallbackImageTranslate : labels.imageOcrAndTranslate
    : usesCloudOcr ? labels.cloudOcrOnly : cloudFallback ? labels.fallbackOcrOnly : labels.imageOcrOnly;
  const translationBusy = workspace.ocrLoading || workspace.translating;
  const translationUnavailable = !hasSourceText || translationBusy;
  const recognizedLines = workspace.ocrLoading ? 0 : workspace.snapshot.textLines.length;
  const sourceStats = recognizedLines
    ? labels.ocrDetectedSummary.replace("{lines}", String(recognizedLines)).replace("{characters}", String(sourceCharacterCount))
    : labels.characterCount.replace("{count}", String(sourceCharacterCount));
  const reviewHint = workspace.snapshot.requiresReview ? labels.ocrNeedsReview : isOcrTextEdited ? labels.ocrTextEdited : "";
  // 已完成的结果使用实际返回的语言，正在输入时显示下一次翻译的目标。
  const resultLanguage = hasTranslationText && workspace.snapshot.sourceText === workspace.textInput
    ? workspace.snapshot.targetLang
    : hasSourceText ? resolveTargetLang(workspace.textInput, workspace.targetLang) : undefined;
  const canPinResult = workspace.pinned || hasTranslationText;
  const providerName = translatorProviderDetailLabel(
    configQuery.data?.translator.provider, configQuery.data?.translator.snaptext_cloud.endpoint, labels,
  );

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      imageLoadIdRef.current += 1;
      void stopVoiceInput(false);
      // 离开页面只取消本页拥有的请求，不能取消刚由原生事件发起的新任务。
      if (translationRunIdRef.current > 0 && workspace.isTranslationCurrent(translationRunIdRef.current)) {
        workspace.cancelTranslation();
      }
    };
  }, [workspace.cancelTranslation, workspace.isTranslationCurrent]);

  useEffect(() => {
    // A new OCR result starts with the review panel closed so it never obscures the fresh source text.
    setOcrReviewOpen(false);
  }, [workspace.snapshot.sourceText, workspace.snapshot.textLines.length]);

  useEffect(() => {
    let mounted = true;
    voiceInputSupported()
      .then((supported) => {
        if (mounted) setVoiceInputAvailable(supported);
      })
      .catch(() => {
        if (mounted) setVoiceInputAvailable(false);
      });
    return () => {
      mounted = false;
    };
  }, []);

  // 用户编辑或新任务接管工作区时，草稿已同步失效，随后释放对应的麦克风。
  useEffect(() => {
    const session = voiceSessionRef.current;
    if (session && !session.draft.isCurrent()) void stopVoiceInput(false);
  }, [workspace]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void tauriListen<VoiceInputPartialPayload>(events.voiceInputPartial, (event) => {
      const session = voiceSessionRef.current;
      if (disposed || !session || event.payload.session_id !== session.draft.sessionId) return;
      session.draft.update(event.payload.text);
    }).then((cleanup) => {
      if (disposed) {
        cleanup();
      } else {
        unlisten = cleanup;
      }
    }).catch((error) => {
      if (!disposed) workspace.showError(errorMessage(error));
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (speechReady || !activeSpeechKey) return;
    // 语音配置关闭后立即停止当前朗读，避免系统朗读继续播放。
    stopSpeech();
    setActiveSpeechKey(null);
  }, [activeSpeechKey, speechReady]);

  // 内容替换时丢弃旧选区，打开收录框后用户可以在草稿内继续修改。
  useEffect(() => {
    setSourceSelection("");
    setResultSelection("");
  }, [workspace.textInput, workspace.snapshot.result]);

  // 输入、译文或记录切换会废弃旧音频；离开主页面时同样清理。
  useEffect(() => {
    stopSpeech();
    setActiveSpeechKey(null);
    return () => stopSpeech();
  }, [workspace.textInput, workspace.snapshot.sourceText, workspace.snapshot.result]);

  // 防抖跟随共享输入代次。取消、原生任务或切换页面都会清理旧定时器。
  useEffect(() => {
    setDebouncedTranslationId(null);
    const id = workspace.autoTranslationId;
    if (id === null || !canAutoTranslate) return;
    const timeout = window.setTimeout(() => {
      if (workspace.isTranslationCurrent(id)) setDebouncedTranslationId(id);
    }, AUTO_TRANSLATE_DEBOUNCE_MS);
    return () => window.clearTimeout(timeout);
  }, [canAutoTranslate, workspace.autoTranslationId, workspace.isTranslationCurrent]);

  // 先显示原文，再消费当前代次的一次性请求。显式翻译独立于自动翻译设置。
  useEffect(() => {
    const id = workspace.immediateTranslationId;
    if (id === null || !workspace.isTranslationCurrent(id)) return;
    if (!hasSourceText || (workspace.translationMode === "follow" && !autoTranslateEnabled)) {
      workspace.cancelTranslation();
      return;
    }
    return scheduleImmediateTranslation(id, workspace.isTranslationCurrent, handleTranslateText);
  }, [workspace.immediateTranslationId, autoTranslateEnabled, hasSourceText, workspace.translationMode]);

  // 旧 IPC 的完成时间不影响新原文的防抖和请求。
  useEffect(() => {
    if (debouncedTranslationId === null || !workspace.isTranslationCurrent(debouncedTranslationId)) return;
    if (!canAutoTranslate || translationBusy) return;
    setDebouncedTranslationId(null);
    void handleTranslateText();
  }, [debouncedTranslationId, canAutoTranslate, translationBusy]);

  /** 各入口按当前文字和语言翻译，仅接受仍属于这一代输入的结果。 */
  async function handleTranslateText() {
    const sourceText = workspace.textInput;
    if (!sourceText.trim()) {
      workspace.showError(labels.textInputRequired);
      return;
    }
    const sourceLang = resolveSourceLang(sourceText, workspace.sourceLang) ?? AUTO_SOURCE_LANG;
    const targetLang = resolveTargetLang(sourceText, workspace.targetLang);
    const runId = workspace.beginTranslation();
    const requestId = crypto.randomUUID();
    translationRunIdRef.current = runId;
    setLastFailure(null);
    await runTranslationTask({
      id: runId,
      isCurrent: (id) => mountedRef.current && workspace.isTranslationCurrent(id),
      run: () => translateTextMutation.mutateAsync({
        sourceText,
        sourceLang,
        targetLang,
        ...translationContext(workspace.snapshot, sourceText),
        requestId,
      }),
      apply: (record) => {
        workspace.setTranslationResultOnly(record);
        confirmTranslation(record, requestId);
        workspace.setStatus(labels.textTranslated);
      },
      fail: (error) => {
        const detail = errorMessage(error);
        const message = /too long|payload too large|\b413\b/i.test(detail) ? labels.translationTooLong : detail;
        setLastFailure({ runId, message });
        // 译文区已经提供可重试的错误说明，重试后随任务编号一起清除。
        workspace.setStatus(message);
      },
      finish: () => workspace.finishTranslation(runId),
    });
  }

  /** 取消正在执行的翻译并废弃迟到的响应。 */
  function handleCancelTranslation() {
    if (!workspace.translating) return;
    workspace.cancelTranslation();
    // 解除旧请求对自动翻译队列的占用。其迟到的响应仍由工作区代次拦截。
    translateTextMutation.reset();
    workspace.setStatus(labels.translationCancelled);
  }

  /** 使用当前原文和语言重试翻译，避免再次提交图片。 */
  function handleRetryTranslation() {
    if (!failedTranslation || translationUnavailable) return;
    void handleTranslateText();
  }

  /** 图片参数改变时同时作废未完成的解码、识别和翻译任务。 */
  function invalidateImageTask() {
    imageLoadIdRef.current += 1;
    workspace.cancelTranslation();
  }

  /** 预处理变更只更新预览，等待用户重新确认选区。 */
  function setImagePreprocess(update: React.SetStateAction<ImagePreprocessOptions>) {
    invalidateImageTask();
    updateImagePreprocess(update);
  }

  /** 先验证类型和大小，再替换当前图片及其选区。 */
  async function loadImageFile(file: File, processAfterLoad = false) {
    if (!file.type || !["image/png", "image/jpeg", "image/webp"].includes(file.type)) {
      workspace.showError(labels.unsupportedImageType);
      return;
    }
    if (file.size > 25 * 1024 * 1024) {
      workspace.showError(labels.imageTooLarge);
      return;
    }

    const loadId = ++imageLoadIdRef.current;
    const inputId = workspace.cancelTranslation();
    try {
      const dataUrl = await readFileAsDataUrl(file);
      const dimensions = await readImageDimensions(dataUrl);
      if (loadId !== imageLoadIdRef.current || !workspace.isTranslationCurrent(inputId)) return;
      const nextImageInput: ImageInput = {
        dataUrl,
        width: dimensions.width,
        height: dimensions.height,
        name: file.name || labels.imageFileName,
      };
      setImageInput(nextImageInput);
      setImageCrop(null);
      setImageCropDrag(null);
      setImageViewerOpen(false);
      setImageSettingsOpen(false);
      workspace.setStatus(labels.imageLoaded);
      if (processAfterLoad && configRef.current?.ocr.cloud_fallback === false) {
        // 纯本机粘贴可立即识别。仅在粘贴和解码完成时均允许自动翻译才继续翻译。
        void handleImageProcess("follow", nextImageInput, null);
      }
    } catch (error) {
      if (loadId !== imageLoadIdRef.current || !workspace.isTranslationCurrent(inputId)) return;
      workspace.showError(errorMessage(error));
    }
  }

  /** 只为外部文件启用投放提示，保留编辑器的原生文本拖放。 */
  function handleFileDrag(event: React.DragEvent<HTMLElement>) {
    if (!event.dataTransfer.types.includes("Files")) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "copy";
    setDraggingFile(true);
  }

  /** 拖入文件经过子控件时，保持整个工作台的投放提示。 */
  function handleFileLeave(event: React.DragEvent<HTMLElement>) {
    if (event.relatedTarget instanceof Node && event.currentTarget.contains(event.relatedTarget)) return;
    setDraggingFile(false);
  }

  /** 在工作台内释放文件后，通过统一的导入流程加载图片。 */
  function handleImageDrop(event: React.DragEvent<HTMLElement>) {
    setDraggingFile(false);
    if (!event.dataTransfer.files.length) return;
    event.preventDefault();
    const file = Array.from(event.dataTransfer.files).find((candidate) => candidate.type.startsWith("image/"));
    if (file) void loadImageFile(file);
    else if (event.dataTransfer.files.length) workspace.showError(labels.unsupportedImageType);
  }

  /** 只有确定为纯本机识别时才自动处理粘贴图片，文字仍使用原生粘贴。 */
  function handleImagePaste(event: React.ClipboardEvent<HTMLElement>) {
    const file = Array.from(event.clipboardData.files).find((candidate) => candidate.type.startsWith("image/"));
    if (!file) return;
    event.preventDefault();
    // 只有确认使用纯本机 OCR 时才直接处理粘贴内容，可能上传时先允许用户裁剪。
    void loadImageFile(file, !usesCloudOcr && configQuery.data?.ocr.cloud_fallback === false);
  }

  /** 从任一入口关闭预览时丢弃拖动草稿，保留已确认的裁剪区域。 */
  function handleImageViewerOpenChange(open: boolean) {
    setImageViewerOpen(open);
    if (!open) setImageCropDrag(null);
  }

  /** 在预览中重新框选，确认新区域时使旧识别失效。 */
  function handleImageCropPointerDown(event: React.PointerEvent<HTMLDivElement>) {
    if (!imageInput || imageCropDrag || event.button !== 0 || !event.isPrimary) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    const { x, y } = imagePreviewPoint(event);
    setImageCropDrag({ pointerId: event.pointerId, startX: x, startY: y, endX: x, endY: y });
  }

  /** Updates the visible crop rectangle while the pointer is held down. */
  function handleImageCropPointerMove(event: React.PointerEvent<HTMLDivElement>) {
    if (imageCropDrag?.pointerId !== event.pointerId) return;
    const { x, y } = imagePreviewPoint(event);
    setImageCropDrag({ ...imageCropDrag, endX: x, endY: y });
  }

  /** 将预览选区换算为原图像素坐标并废弃旧任务。 */
  function handleImageCropPointerUp(event: React.PointerEvent<HTMLDivElement>) {
    if (!imageInput || imageCropDrag?.pointerId !== event.pointerId) return;
    const { x, y, width, height } = imagePreviewPoint(event);
    const selection = boxFromPoints(imageCropDrag.startX * width, imageCropDrag.startY * height, x * width, y * height);
    setImageCropDrag(null);
    const region = selectionToRegion(selection, imageInput, width, height, 4);
    if (!region) {
      if (selection.width >= 1 || selection.height >= 1) {
        workspace.setStatus(labels.selectedRegionTooSmall);
      }
      return;
    }
    invalidateImageTask();
    setImageCrop(region);
    workspace.setStatus(labels.imageCropReady);
  }

  /** Restores the last committed crop when a pointer gesture is cancelled. */
  function handleImageCropPointerCancel(event: React.PointerEvent<HTMLDivElement>) {
    if (imageCropDrag?.pointerId === event.pointerId) setImageCropDrag(null);
  }

  /** 重置裁剪后保留原图，重新等待用户确认识别。 */
  function handleClearImageCrop() {
    invalidateImageTask();
    setImageCrop(null);
    setImageCropDrag(null);
    workspace.setStatus(labels.imageCropCleared);
  }

  /** 每张图片只提交一次识别。后续翻译统一使用工作台的可编辑原文。 */
  async function handleImageProcess(
    mode: OcrMode,
    inputOverride?: ImageInput,
    cropOverride?: Region | null,
  ) {
    const input = inputOverride ?? imageInput;
    if (!input || (imageProcessing && !inputOverride)) return;
    const runId = workspace.beginOcr();
    translationRunIdRef.current = runId;
    const autoAtStart = autoTranslateEnabled && configRef.current?.ui.auto_translate === true;
    workspace.setStatus(labels.imageProcessing);
    const crop = cropOverride === undefined ? imageCrop : cropOverride;
    const bbox = crop ?? { x: 0, y: 0, width: input.width, height: input.height };
    await runTranslationTask({
      id: runId,
      isCurrent: (id) => mountedRef.current && workspace.isTranslationCurrent(id),
      run: () => ocrImageRegion(input.dataUrl, bbox, imagePreprocess),
      apply: (result) => {
        const send = shouldTranslateOcr(mode, autoAtStart, configRef.current?.ui.auto_translate === true);
        workspace.setOcrTextInput(result.source_text, "image", result.text_lines, mode, send);
        workspace.setStatus(labels.imageOcrReady);
        setImageSettingsOpen(false);
      },
      fail: (error) => workspace.setOcrFailure({ source: "image", mode, message: errorMessage(error) }),
      finish: () => workspace.finishTranslation(runId),
    });
  }

  /** 移除图片时保留已识别或校对过的原文。 */
  function handleRemoveImage() {
    invalidateImageTask();
    setImageInput(null);
    setImageCrop(null);
    setImageCropDrag(null);
    setImageViewerOpen(false);
    setImageSettingsOpen(false);
    workspace.setStatus(labels.ready);
  }

  /** 记住校对入口，使 Escape 和关闭按钮都能还原键盘焦点。 */
  function openOcrReview(event: React.MouseEvent<HTMLButtonElement>) {
    reviewReturnFocusRef.current = event.currentTarget;
    setOcrReviewOpen(true);
  }

  /** 校对弹层释放焦点后，选中的原文可直接覆盖输入。 */
  function restoreOcrReviewFocus(event: Event) {
    event.preventDefault();
    reviewReturnFocusRef.current?.focus();
    reviewReturnFocusRef.current = null;
  }

  /** 按原文顺序匹配低置信度行，再将焦点交给校对区。 */
  function handleLocateOcrLine(lineIndex: number) {
    const line = workspace.snapshot.textLines[lineIndex];
    if (!line || !sourceTextareaRef.current) return;
    if (isOcrTextEdited) {
      workspace.setStatus(labels.ocrTextEdited);
      return;
    }
    const range = ocrLineSelectionRange(workspace.textInput, workspace.snapshot.textLines, lineIndex);
    if (!range) return;
    reviewReturnFocusRef.current = sourceTextareaRef.current;
    sourceTextareaRef.current.setSelectionRange(range.start, range.end);
    setOcrReviewOpen(false);
    workspace.setStatus(`${labels.ocrLineLocated}: ${line.text}`);
  }

  /** Keeps review metadata visible while marking the OCR aggregate as edited. */
  function handleSourceTextChange(value: string) {
    const wasAwaitingReview = workspace.snapshot.requiresReview;
    const previousValue = workspace.textInput;
    workspace.setTextInput(value);
    if (wasAwaitingReview && value !== previousValue) {
      workspace.setStatus(labels.ocrTextEdited);
    }
  }

  /** 从工作台工具栏启动原生截图选区。 */
  async function handleStartOverlay(mode: OcrMode) {
    const launchId = workspace.cancelTranslation();
    try {
      workspace.setStatus(labels.startOverlay);
      await startScreenshotOverlay(ocrOverride(mode));
    } catch (error) {
      if (!mountedRef.current || !workspace.isTranslationCurrent(launchId)) return;
      if (isScreenshotSelectionCancelled(error)) {
        workspace.setStatus(labels.ready);
        return;
      }
      workspace.setOcrFailure({ source: "screenshot", message: errorMessage(error), mode });
    }
  }

  /** 按当前栏的显示内容复制，保留用户输入的缩进与换行。 */
  async function handleCopyText(text: string) {
    if (!text.trim()) {
      workspace.showError(labels.noResultToCopy);
      return;
    }
    try {
      await copyText(text);
      workspace.setStatus(labels.resultCopied);
      workspace.showToast(labels.resultCopied, undefined, "success");
    } catch (error) {
      workspace.showError(errorMessage(error));
    }
  }

  /** 清空原文和译文并停止关联的语音操作。 */
  function handleClearWorkspaceText() {
    stopSpeech();
    setActiveSpeechKey(null);
    void stopVoiceInput(false);
    workspace.clearTextPanels();
    workspace.setStatus(labels.workspaceTextCleared);
  }

  /** 交换两栏内容及对应语言，保留已完成的结果。 */
  function handleSwapTranslation() {
    const nextTextInput = workspace.snapshot.result.trim();
    if (!nextTextInput || !canSwapTranslation) return;
    const previousSourceText = workspace.snapshot.sourceText.trim() || workspace.textInput;
    const nextSourceLang = normalizeTargetLang(workspace.snapshot.targetLang || workspace.targetLang);
    const nextTargetLang = resolveSourceSpeechLang(previousSourceText, workspace.sourceLang);
    stopSpeech();
    setActiveSpeechKey(null);
    void stopVoiceInput(false);
    workspace.setSourceLang(nextSourceLang);
    workspace.setTargetLang(nextTargetLang);
    workspace.swapTextPanels({
      sourceText: nextTextInput,
      translatedText: previousSourceText,
      targetLang: nextTargetLang,
    });
  }

  /** 快捷开关与设置页共用配置缓存、串行保存及失败回滚。 */
  function changeAutoTranslate(checked: boolean) {
    const config = configQuery.data;
    if (!config) return;
    updateConfigMutation.mutate(
      { ...config, ui: { ...config.ui, auto_translate: checked } },
      { onError: (error) => workspace.showError(errorMessage(error)) },
    );
  }

  /** 打开当前工作台关联的翻译服务设置。 */
  function handleConfigureProvider() {
    if (!configQuery.data) return;
    setProviderSaveError("");
    setProviderDialogOpen(true);
  }

  /** 将服务商修改合并进当前配置，保留其他工作台偏好。 */
  async function saveProviderConfig(nextConfig: NonNullable<typeof configQuery.data>) {
    if (!configQuery.data) return;
    try {
      setProviderSaveError("");
      const mergedConfig = mergeProviderConfig(configQuery.data, nextConfig);
      await updateConfigMutation.mutateAsync(sanitizeProviderConfig(mergedConfig));
      setProviderDialogOpen(false);
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      setProviderSaveError(message);
      workspace.showError(message);
    }
  }

  /** 所有原文、译文和词典发音共用可取消的朗读链路。 */
  async function handleSpeak(
    text: string,
    lang: string,
    key: string,
    accent?: SpeechAccent,
    audioUrl?: string | null,
  ) {
    if (!text.trim()) {
      workspace.showError(labels.noSpeechText);
      return;
    }
    if (!speechReady) {
      workspace.showError(
        configQuery.data?.speech.enabled === false
          ? labels.speechDisabled
          : labels.speechUnsupported,
      );
      return;
    }
    if (activeSpeechKey === key) {
      stopSpeech();
      setActiveSpeechKey(null);
      return;
    }
    try {
      setSpeechPreparing(true);
      setActiveSpeechKey(key);
      let playbackStarted = false;
      const speechInput = {
        text,
        lang,
        config: configQuery.data?.speech,
        englishAccent: accent,
        /** 收到可播放的音频后才结束按钮的等待提示。 */
        onStart: () => {
          playbackStarted = true;
          setSpeechPreparing(false);
          workspace.setStatus(labels.speechStarted);
        },
        onEnd: () => setActiveSpeechKey((current) => (current === key ? null : current)),
        onNotice: (message: string) => workspace.showToast(message),
        onError: (message?: string) => {
          setActiveSpeechKey((current) => (current === key ? null : current));
          // 启动前的错误由下方 catch 提示，开始播放后的中断由此回调提示。
          if (playbackStarted && message) workspace.showError(message);
        },
      };
      workspace.setStatus(labels.speechPreparing);
      await speakText({ ...speechInput, audioUrl: audioUrl ?? undefined });
    } catch (error) {
      setActiveSpeechKey((current) => (current === key ? null : current));
      workspace.showError(errorMessage(error));
    }
  }

  /** 录音启动期间同步占用会话，防止连续点击发出多个启动命令。 */
  async function handleToggleVoiceInput() {
    if (voiceInputActive) {
      await stopVoiceInput(true);
      return;
    }
    if (voicePhase !== "idle" || voiceSessionRef.current) return;
    if (!voiceInputAvailable) {
      workspace.showError(labels.voiceInputUnsupported);
      return;
    }

    stopSpeech();
    setActiveSpeechKey(null);
    const draft = workspace.beginDictation();
    const locale = nativeVoiceInputLocaleForLanguage(workspace.sourceLang, workspace.textInput, configQuery.data?.ui.language);
    const session = { draft, started: startNativeVoiceInput(locale, draft.sessionId) };
    voiceSessionRef.current = session;
    setVoicePhase("starting");
    try {
      await session.started;
      if (voiceSessionRef.current !== session) return;
      if (!draft.isCurrent()) {
        await stopVoiceInput(false);
        return;
      }
      setVoicePhase("listening");
      workspace.setStatus(labels.voiceInputListening);
    } catch (error) {
      if (voiceSessionRef.current !== session) return;
      voiceSessionRef.current = null;
      setVoicePhase("idle");
      if (draft.isCurrent()) {
        draft.finish(null);
        workspace.showError(errorMessage(error));
      }
    }
  }

  /** 先拒收迟到的语音事件，再等待原生停止。仅主动停止且仍拥有输入框时提交最终文字。 */
  async function stopVoiceInput(appendResult: boolean) {
    const session = voiceSessionRef.current;
    if (!session) return;
    voiceSessionRef.current = null;
    const { draft } = session;
    if (mountedRef.current) setVoicePhase("stopping");
    try {
      if (appendResult) workspace.setStatus(labels.voiceInputRecognizing);
      await session.started;
      const result = await stopNativeVoiceInput(draft.sessionId);
      if (!appendResult || !mountedRef.current || !draft.isCurrent()) return;
      const changed = draft.finish(result.text);
      workspace.setStatus(changed ? labels.voiceInputCompleted : labels.ready);
    } catch (error) {
      if (appendResult && mountedRef.current && draft.isCurrent()) {
        draft.finish(null);
        workspace.setStatus(labels.ready);
        workspace.showError(errorMessage(error));
      }
    } finally {
      if (mountedRef.current) setVoicePhase("idle");
    }
  }

  /** 根据文本语言和发音偏好生成各栏的朗读操作。 */
  function renderSpeechButtons(text: string, lang: string, scope: "source" | "translation", label: string) {
    const speechText = text.trim();
    // 空态不展示播放入口，避免把占位提示误认为可朗读内容。
    if (!speechText) return null;
    if (!speechReady) return null;
    const disabled = !speechReady;
    const tooltipLabel = configQuery.data?.speech.enabled === false
      ? labels.speechEnableToPlay
      : !speechReady
        ? labels.speechUnsupported
        : label;
    if (lang === "en") {
      const englishAccents = visibleEnglishAccents(configQuery.data?.speech.english_accents);
      return (
        <>
          {englishAccents.includes("american") ? (
            <SpeechButton
              active={activeSpeechKey === `${scope}:american`}
              preparingLabel={speechPreparing ? labels.speechPreparing : undefined}
              accentLabel={labels.englishAccentAmericanShort}
              ariaLabel={disabled ? tooltipLabel : `${label}: ${labels.englishAccentAmerican}`}
              disabled={disabled}
              tooltipLabel={disabled ? tooltipLabel : undefined}
              onClick={() => handleSpeak(text, lang, `${scope}:american`, "american")}
            />
          ) : null}
          {englishAccents.includes("british") ? (
            <SpeechButton
              active={activeSpeechKey === `${scope}:british`}
              preparingLabel={speechPreparing ? labels.speechPreparing : undefined}
              accentLabel={labels.englishAccentBritishShort}
              ariaLabel={disabled ? tooltipLabel : `${label}: ${labels.englishAccentBritish}`}
              disabled={disabled}
              tooltipLabel={disabled ? tooltipLabel : undefined}
              onClick={() => handleSpeak(text, lang, `${scope}:british`, "british")}
            />
          ) : null}
        </>
      );
    }
    return (
      <SpeechButton
        active={activeSpeechKey === `${scope}:default`}
        preparingLabel={speechPreparing ? labels.speechPreparing : undefined}
        ariaLabel={tooltipLabel}
        disabled={disabled}
        onClick={() => handleSpeak(text, lang, `${scope}:default`)}
      />
    );
  }

  /** 创建或收起展示当前译文的原生置顶窗口。 */
  async function handleTogglePin() {
    if (workspace.pinned) {
      try {
        await unpinResultWindow();
        workspace.setPinned(false);
        workspace.setStatus(labels.resultUnpinned);
      } catch (error) {
        workspace.showError(errorMessage(error));
      }
      return;
    }
    if (!hasTranslationText) {
      workspace.showError(labels.noResultToPin);
      return;
    }
    try {
      await pinMutation.mutateAsync(currentResult);
      workspace.setPinned(true);
      workspace.setStatus(labels.resultPinned);
    } catch (error) {
      workspace.showError(errorMessage(error));
    }
  }

  return (
    <>
    <section
      className="translation-desk"
      aria-labelledby="workspace-title"
      onDragOver={handleFileDrag}
      onDragLeave={handleFileLeave}
      onDrop={handleImageDrop}
      onPaste={handleImagePaste}
    >
      <header className="desk-heading">
        <h1 className="sr-only" id="workspace-title">{labels.workspaceTitle}</h1>
        <div className="desk-service">
          <button type="button" className="service-picker" disabled={!configQuery.data} onClick={handleConfigureProvider} aria-label={`${labels.configureProvider}: ${providerName}`} title={providerName}>
            <Cloud size={15} aria-hidden="true" /><span>{providerName}</span><ChevronDown size={12} aria-hidden="true" />
          </button>
          <label className="desk-auto">
            <span>{labels.autoTranslate}</span>
            <Switch aria-label={labels.autoTranslate} checked={autoTranslateEnabled} disabled={!configQuery.data || updateConfigMutation.isPending} onCheckedChange={changeAutoTranslate} />
          </label>
        </div>
        <div className="desk-heading-actions">
          <ImagePickerButton labels={labels} onFile={loadImageFile} />
          <OcrAction labels={labels} label={labels.screenshotAction} screenshot onRun={handleStartOverlay} />
        </div>
      </header>
      {imageInput && (
        <ImageAttachment
          image={imageInput}
          labels={labels}
          previewFilter={`${imagePreprocess.grayscale ? "grayscale(1) " : ""}contrast(${imagePreprocess.contrast})`}
          busy={imageProcessing}
          settingsOpen={imageSettingsOpen}
          processLabel={imageProcessLabel}
          onPreview={() => setImageViewerOpen(true)}
          onProcess={handleImageProcess}
          onSettings={() => setImageSettingsOpen(true)}
        />
      )}
      {ocrFailure && (
        <div className="ocr-failure" role="alert">
          <span title={ocrFailure.message}>{ocrFailure.message}</span>
          {ocrFailure.source === "screenshot" ? (
            <Button size="sm" variant="secondary" onClick={() => void handleStartOverlay(ocrFailure.mode)}>
              {labels.retakeScreenshot}
            </Button>
          ) : imageInput && (
            <Button size="sm" variant="secondary" onClick={() => void handleImageProcess(ocrFailure.mode)}>
              {labels.retryOcr}
            </Button>
          )}
        </div>
      )}
      <div className="editor-spread">
        {draggingFile && (
          <div className="desk-drop-overlay" role="status"><ImagePlus size={28} aria-hidden="true" />{labels.imageDropAction}</div>
        )}
        <section className="editor-pane" aria-labelledby="source-title">
          <header className="pane-heading">
            <div className="pane-title-group">
              <h2 id="source-title">{labels.sourceText}</h2>
              {sourceSelection && !workspace.ocrLoading && (
                <AddWordButton label={labels.vocabularySource}
                  draft={wordDraft(sourceSelection, selectedLanguage(sourceSelection, workspace.textInput, workspace.sourceLang), currentResult.dictionary_entries)} />
              )}
              {hasSourceText && !workspace.ocrLoading && (
                <span className="source-stats" title={sourceStats}>{sourceStats}</span>
              )}
            </div>
            <LanguageCombobox
              ariaLabel={labels.sourceLanguage}
              className="desk-language"
              includeAuto
              labels={labels}
              resolvedLanguage={detectedSourceLang}
              resolvedLabelFormat={labels.autoDetectedLanguage}
              uiLanguage={configQuery.data?.ui.language}
              value={workspace.sourceLang}
              onChange={workspace.setSourceLang}
            />
          </header>
          <div className="editor-body" aria-busy={workspace.ocrLoading}>
            <Textarea
              aria-label={labels.sourceText}
              className="desk-textarea"
              value={workspace.ocrLoading ? "" : workspace.textInput}
              onChange={(event) => handleSourceTextChange(event.target.value)}
              ref={sourceTextareaRef}
              onSelect={(event) => {
                setSourceSelection(selectedText(event.currentTarget));
                setResultSelection("");
              }}
              onKeyDown={(event) => {
                // Shift+Enter 保留换行；输入法正在组词时由系统处理回车。
                if (event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing) return;
                event.preventDefault();
                if (!translationBusy) void handleTranslateText();
              }}
              placeholder={workspace.ocrLoading ? labels.ocrSelectedRegion : labels.textInputPlaceholder}
              disabled={workspace.ocrLoading}
            />
            {workspace.ocrLoading ? (
              // OCR happens outside the main window, so the source input needs its own busy state.
              <div className="workspace-textarea-loading" aria-live="polite">
                <div className="workspace-loading-message workspace-loading-message-with-action">
                  <span className="workspace-loading-copy">
                    <LoaderCircle size={18} aria-hidden="true" />
                    <span>{imageProcessing ? labels.imageProcessing : labels.ocrSelectedRegion}</span>
                  </span>
                  <IconTooltipButton label={labels.cancelOcr} onClick={workspace.cancelTranslation} size="icon" variant="secondary">
                    <X size={15} />
                  </IconTooltipButton>
                </div>
                <div className="workspace-loading-bar" aria-hidden="true" />
              </div>
            ) : null}
          </div>
          {/* 校对提示靠近手动翻译入口，不挤占语言选择器或改变两栏正文的起点。 */}
          {hasSourceText && !workspace.ocrLoading && (lowConfidenceLines.length > 0 || reviewHint) && (
            <div className="ocr-review">
              {lowConfidenceLines.length > 0 && (
                <button
                  className="review-action" type="button" aria-haspopup="dialog" aria-expanded={ocrReviewOpen}
                  title={labels.ocrConfidenceReview} onClick={openOcrReview}
                >
                  <Crosshair size={13} aria-hidden="true" />{labels.reviewLines.replace("{count}", String(lowConfidenceLines.length))}
                </button>
              )}
              {reviewHint && <span>{reviewHint}</span>}
            </div>
          )}
          <footer className="pane-footer">
            <div className="pane-tools">
              {hasSourceText && !workspace.ocrLoading && <FavoriteButton item={original} selected={favoriteStates.data?.[0]} onRetryFavorite={favoriteStates.retry} />}
              {voiceInputAvailable && (
                <IconTooltipButton
                  disabled={!voiceInputActive && (voicePhase !== "idle" || translationBusy)}
                  label={voiceInputActive ? labels.stopVoiceInput : labels.startVoiceInput}
                  onClick={handleToggleVoiceInput}
                  pressed={voiceInputActive}
                  variant="ghost"
                >
                  <Mic size={16} />
                </IconTooltipButton>
              )}
              {renderSpeechButtons(workspace.textInput, sourceSpeechLang, "source", labels.playSource)}
              {detectedSourceLang === "zh_cn" && !workspace.ocrLoading && (
                <SourcePinyin text={workspace.textInput} labels={labels} />
              )}
            </div>
            <div className="pane-tools">
              {hasSourceText && (showTranslateButton ? (
                <IconTooltipButton disabled={workspace.translating || workspace.ocrLoading} label={labels.clearWorkspaceText} onClick={handleClearWorkspaceText} variant="ghost">
                  <X size={15} />
                </IconTooltipButton>
              ) : (
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button size="icon" variant="ghost" aria-label={labels.sourceActions} title={labels.sourceActions}><MoreHorizontal size={17} /></Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end" side="top">
                    <DropdownMenuItem disabled={translationUnavailable} onSelect={() => void handleTranslateText()}>
                      <RefreshCw size={14} />{hasTranslationText ? labels.retranslate : labels.translateNow}
                    </DropdownMenuItem>
                    <DropdownMenuItem disabled={workspace.translating || workspace.ocrLoading} onSelect={handleClearWorkspaceText}>
                      <X size={14} />{labels.clearWorkspaceText}
                    </DropdownMenuItem>
                  </DropdownMenuContent>
                </DropdownMenu>
              ))}
              <Button
                className="copy-action"
                aria-label={labels.copySource}
                title={labels.copySource}
                disabled={!hasSourceText || workspace.ocrLoading}
                size={showTranslateButton ? "icon" : "sm"}
                variant="ghost"
                onClick={() => void handleCopyText(workspace.textInput)}
              >
                <Copy size={14} aria-hidden="true" />{!showTranslateButton && labels.copySource}
              </Button>
              {showTranslateButton && (
                <Button className="translate-action" size="sm" variant="primary" disabled={translationUnavailable} onClick={() => void handleTranslateText()}>
                  {labels.translateNow}<CornerDownLeft size={13} aria-hidden="true" />
                </Button>
              )}
            </div>
          </footer>
        </section>

        <div className="editor-swap">
          <IconTooltipButton disabled={!canSwapTranslation} label={labels.swapSourceTranslation} onClick={handleSwapTranslation} variant="ghost">
            <ArrowLeftRight size={14} />
          </IconTooltipButton>
        </div>

        <section className="editor-pane result-pane" aria-labelledby="translation-title">
          <header className="pane-heading">
            <div className="pane-title-group">
              <h2 id="translation-title">{labels.translationText}</h2>
              {resultSelection && !translationBusy && (
                <AddWordButton label={labels.vocabularyTranslation}
                  draft={wordDraft(resultSelection, workspace.snapshot.targetLang, currentResult.dictionary_entries)} />
              )}
            </div>
            <LanguageCombobox
              ariaLabel={labels.targetLanguage}
              className="desk-language"
              includeAuto
              labels={labels}
              resolvedLanguage={resultLanguage}
              uiLanguage={configQuery.data?.ui.language}
              value={workspace.targetLang}
              onChange={workspace.setTargetLang}
            />
          </header>
          <div className="editor-body" aria-busy={workspace.translating}>
            <Textarea
              aria-label={labels.translationText}
              className="desk-textarea"
              value={workspace.translating ? "" : workspace.snapshot.result}
              onSelect={(event) => {
                setResultSelection(selectedText(event.currentTarget));
                setSourceSelection("");
              }}
              readOnly
            />
            {!workspace.translating && !hasTranslationText && !failedTranslation && (
              <div className="result-empty">
                <span className="empty-pages" aria-hidden="true">
                  <i className="empty-page-back">A</i><i className="empty-page-front">文</i>
                </span>
                <span>{labels.translationPlaceholder}</span>
              </div>
            )}
            {workspace.translating ? (
              // Translation can follow OCR immediately, so the result box mirrors the same busy treatment.
              <div className="workspace-textarea-loading" aria-live="polite">
                <div className="workspace-loading-message workspace-loading-message-with-action">
                  <span className="workspace-loading-copy">
                    <LoaderCircle size={18} aria-hidden="true" />
                    <span>{labels.translating}</span>
                  </span>
                  <IconTooltipButton
                    label={labels.cancelTranslation}
                    onClick={handleCancelTranslation}
                    size="icon"
                    variant="secondary"
                  >
                    <X size={15} />
                  </IconTooltipButton>
                </div>
                <div className="workspace-loading-bar" aria-hidden="true" />
              </div>
            ) : null}
            {!workspace.translating && failedTranslation ? (
              <div className="workspace-translation-error" role="alert">
                <span>{failedTranslation.message}</span>
                <IconTooltipButton
                  disabled={translationUnavailable}
                  label={labels.retryTranslation}
                  onClick={handleRetryTranslation}
                  size="icon"
                  variant="secondary"
                >
                  <RefreshCw size={15} />
                </IconTooltipButton>
              </div>
            ) : null}
          </div>
          <DictionaryPanel
            activeSpeechKey={activeSpeechKey}
            entries={workspace.snapshot.dictionaryEntries}
            source={workspace.textInput}
            sourceLang={workspace.sourceLang}
            translation={workspace.snapshot.result}
            targetLang={workspace.snapshot.targetLang}
            labels={labels}
            onSpeakEntry={(entry, key, language) => handleSpeak(entry.headword, language || resolveSourceSpeechLang(entry.headword), key, undefined, entry.audio_url)}
          />
          <footer className="pane-footer">
            <div className="pane-tools">
              {hasTranslationText && !translationBusy && <FavoriteButton item={currentResult} selected={favoriteStates.data?.[1]} onRetryFavorite={favoriteStates.retry} />}
              {renderSpeechButtons(workspace.snapshot.result, workspace.snapshot.targetLang || workspace.targetLang, "translation", labels.playTranslation)}
              <IconTooltipButton
                disabled={pinMutation.isPending || !canPinResult}
                label={workspace.pinned ? labels.unpin : labels.pin}
                onClick={handleTogglePin}
                pressed={workspace.pinned}
                variant="ghost"
              >
                <Pin size={15} />
              </IconTooltipButton>
            </div>
            <Button className="copy-action" disabled={!hasTranslationText || workspace.translating} size="sm" variant="ghost" onClick={() => void handleCopyText(workspace.snapshot.result)}>
              <Copy size={14} aria-hidden="true" />{labels.copyTranslation}
            </Button>
          </footer>
        </section>
      </div>
    </section>
    {imageInput ? (
      <Dialog open={imageViewerOpen} onOpenChange={handleImageViewerOpenChange}>
        <DialogContent className="workspace-image-viewer-dialog">
          <DialogHeader>
            <DialogTitle>{labels.viewImage}</DialogTitle>
          </DialogHeader>
          <div
            className="workspace-image-viewer-surface"
            style={{ "--image-ratio": imageInput.width / imageInput.height } as React.CSSProperties}
            aria-label={labels.imageCropSurface}
            onPointerDown={handleImageCropPointerDown}
            onPointerMove={handleImageCropPointerMove}
            onPointerUp={handleImageCropPointerUp}
            onPointerCancel={handleImageCropPointerCancel}
            onLostPointerCapture={handleImageCropPointerCancel}
          >
            <img
              className="workspace-image-viewer-preview"
              src={imageInput.dataUrl}
              alt={labels.imagePreviewAlt}
              draggable={false}
              style={{
                filter: `${imagePreprocess.grayscale ? "grayscale(1) " : ""}contrast(${imagePreprocess.contrast})`,
              }}
            />
            {imageCropSelection ? (
              <span className="workspace-image-crop-selection" style={imageCropSelection} />
            ) : null}
          </div>
          <p className="workspace-image-viewer-hint">{labels.imageCropHint}</p>
          <DialogFooter>
            {imageCrop ? (
              <Button
                type="button"
                variant="ghost"
                onClick={handleClearImageCrop}
              >
                {labels.imageCropClear}
              </Button>
            ) : null}
            <Button type="button" variant="secondary" onClick={() => handleImageViewerOpenChange(false)}>
              {labels.closePreview}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    ) : null}
    {imageInput ? (
      <Dialog open={imageSettingsOpen} onOpenChange={setImageSettingsOpen}>
        <DialogContent className="workspace-image-settings-dialog">
          <DialogHeader>
            <DialogTitle>{labels.imageEnhancement}</DialogTitle>
            <DialogDescription>{imageInput.name}</DialogDescription>
          </DialogHeader>
          <div id="workspace-image-preprocess" className="workspace-image-settings-body">
            <div className="workspace-image-preprocess-grid">
              <label className="workspace-image-control">
                <span>{labels.imageScale}</span>
                <Select
                  value={String(imagePreprocess.scale)}
                  onChange={(event) => setImagePreprocess((current) => ({
                    ...current,
                    scale: Number(event.target.value),
                  }))}
                >
                  <option value="0.5">50%</option>
                  <option value="1">100%</option>
                  <option value="1.5">150%</option>
                  <option value="2">200%</option>
                  <option value="3">300%</option>
                </Select>
              </label>
              <label className="workspace-image-control">
                <span>{labels.imageRotation}</span>
                <Select
                  value={String(imagePreprocess.rotation)}
                  onChange={(event) => setImagePreprocess((current) => ({
                    ...current,
                    rotation: Number(event.target.value) as ImagePreprocessOptions["rotation"],
                  }))}
                >
                  <option value="0">0°</option>
                  <option value="90">90°</option>
                  <option value="180">180°</option>
                  <option value="270">270°</option>
                </Select>
              </label>
              <label className="workspace-image-control workspace-image-control-range">
                <span>{labels.imageContrast}: {Math.round(imagePreprocess.contrast * 100)}%</span>
                <input
                  type="range"
                  min="0.5"
                  max="2"
                  step="0.1"
                  value={imagePreprocess.contrast}
                  onChange={(event) => setImagePreprocess((current) => ({
                    ...current,
                    contrast: Number(event.target.value),
                  }))}
                />
              </label>
              <label className="workspace-image-grayscale-control">
                <Checkbox
                  checked={imagePreprocess.grayscale}
                  onCheckedChange={(checked) => setImagePreprocess((current) => ({
                    ...current,
                    grayscale: checked === true,
                  }))}
                />
                <span>{labels.imageGrayscale}</span>
              </label>
              <label className="workspace-image-grayscale-control">
                <Checkbox
                  checked={imagePreprocess.sharpen}
                  onCheckedChange={(checked) => setImagePreprocess((current) => ({
                    ...current,
                    sharpen: checked === true,
                  }))}
                />
                <span>{labels.imageSharpen}</span>
              </label>
            </div>
            {imageCrop ? (
              <Button
                className="workspace-image-settings-clear-crop"
                type="button"
                variant="ghost"
                onClick={handleClearImageCrop}
              >
                <X size={14} />
                {labels.imageCropClear}
              </Button>
            ) : null}
          </div>
          <DialogFooter className="workspace-image-settings-actions">
            <Button
              className="workspace-image-settings-remove"
              type="button"
              variant="ghost"
              onClick={handleRemoveImage}
            >
              <X size={14} />
              {labels.imageRemove}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    ) : null}
    {lowConfidenceLines.length > 0 ? (
      <Dialog open={ocrReviewOpen} onOpenChange={setOcrReviewOpen}>
        <DialogContent className="workspace-ocr-review-dialog" onCloseAutoFocus={restoreOcrReviewFocus}>
          <DialogHeader>
            <DialogTitle>{labels.ocrConfidenceReview}</DialogTitle>
            <DialogDescription>
              {labels.ocrLowConfidenceCount.replace("{count}", String(lowConfidenceLines.length))}
              {isOcrTextEdited ? ` · ${labels.ocrTextEdited}` : ""}
            </DialogDescription>
          </DialogHeader>
          <div className="workspace-ocr-confidence-list" aria-live="polite">
            {lowConfidenceLines.map(({ line, index }) => (
              <button
                className="workspace-ocr-confidence-item"
                disabled={isOcrTextEdited}
                key={`${index}-${line.bbox.x}-${line.bbox.y}`}
                title={line.text}
                type="button"
                onClick={() => handleLocateOcrLine(index)}
              >
                <span className="workspace-ocr-confidence-score">
                  {Math.round(clampConfidence(line.confidence) * 100)}%
                </span>
                <span className="workspace-ocr-confidence-text">{line.text}</span>
                <Crosshair size={14} aria-hidden="true" />
                <span className="sr-only">{labels.locateOcrText}</span>
              </button>
            ))}
          </div>
          <DialogFooter>
            <Button type="button" variant="secondary" onClick={() => setOcrReviewOpen(false)}>
              {labels.close}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    ) : null}
    {configQuery.data ? (
      <ProviderDialog
        config={configQuery.data}
        error={providerSaveError}
        labels={labels}
        open={providerDialogOpen}
        saving={updateConfigMutation.isPending}
        onOpenChange={(open) => {
          setProviderDialogOpen(open);
          if (!open) setProviderSaveError("");
        }}
        onSave={saveProviderConfig}
      />
    ) : null}
    </>
  );

}

/** 打开拼音时才转写原文，长文可在浮层内滚动和选取。 */
function SourcePinyin({ text, labels }: {
  /** 工作台当前的中文原文。 */
  text: string;
  /** 拼音按钮和浮层标题使用的界面文案。 */
  labels: Labels;
}) {
  const [open, setOpen] = useState(false);
  const reading = useMemo(() => open
    ? pinyin(text, { nonZh: "removed", toneType: "symbol" }).replace(/\s+/g, " ").trim()
    : "", [open, text]);
  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger asChild>
        <Button size="sm" variant="ghost" aria-label={labels.sourcePinyin}>{labels.pinyinButton}</Button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content className="desk-popover pinyin-popover" side="top" align="start" sideOffset={8} collisionPadding={12} aria-label={labels.sourcePinyin}>
          <h3>{labels.sourcePinyin}</h3>
          <p tabIndex={0}>{reading}</p>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** Renders a speech control with a tonal active state instead of a primary-action fill. */
function SpeechButton({
  active,
  preparingLabel,
  accentLabel,
  ariaLabel,
  disabled,
  onClick,
  tooltipLabel,
}: {
  active: boolean;
  /** 等待首段音频时，在已点选按钮上展示的提示。 */
  preparingLabel?: string;
  accentLabel?: string;
  ariaLabel: string;
  disabled: boolean;
  onClick: () => void;
  tooltipLabel?: string;
}) {
  return (
    <IconTooltipButton
      className={active ? "workspace-speech-button-active" : undefined}
      onClick={onClick}
      label={active && preparingLabel ? preparingLabel : tooltipLabel ?? ariaLabel}
      pressed={active}
      variant="secondary"
      size={accentLabel ? "md" : "icon"}
      disabled={disabled}
    >
      {active && preparingLabel
        ? <LoaderCircle size={16} className="motion-safe:animate-spin" aria-hidden="true" />
        : <Volume2 size={16} />}
      {accentLabel ? <span>{accentLabel}</span> : null}
    </IconTooltipButton>
  );
}

/** Wraps an icon button with a tooltip and optional toggle semantics. */
function IconTooltipButton({
  children,
  className,
  disabled,
  label,
  onClick,
  pressed,
  size = "icon",
  variant = "secondary",
}: {
  children: React.ReactNode;
  className?: string;
  disabled?: boolean;
  label: string;
  onClick: () => void;
  /** Announces the current toggle state to assistive technology. */
  pressed?: boolean;
  size?: React.ComponentProps<typeof Button>["size"];
  variant?: React.ComponentProps<typeof Button>["variant"];
}) {
  const button = (
    <Button
      aria-label={label}
      aria-pressed={pressed}
      className={className}
      disabled={disabled}
      onClick={onClick}
      size={size}
      variant={variant}
    >
      {children}
    </Button>
  );

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        {disabled ? <span className="inline-flex cursor-not-allowed">{button}</span> : button}
      </TooltipTrigger>
      <TooltipContent>{label}</TooltipContent>
    </Tooltip>
  );
}

function isScreenshotSelectionCancelled(error: unknown) {
  return errorMessage(error).includes("screenshot selection produced no image; status=0");
}

function visibleEnglishAccents(accents?: string[]): SpeechAccent[] {
  if (!accents) return ["american", "british"];
  return accents.filter((accent): accent is SpeechAccent => accent === "american" || accent === "british");
}

/** 预览框与图片等大，将拖出图片的指针限制在边缘，缩放时按比例保留起点。 */
function imagePreviewPoint(event: React.PointerEvent<HTMLDivElement>) {
  const { left, top, width, height } = event.currentTarget.getBoundingClientRect();
  return {
    x: clampNumber((event.clientX - left) / width, 0, 1),
    y: clampNumber((event.clientY - top) / height, 0, 1),
    width,
    height,
  };
}

/** Clamps a numeric value while keeping preview geometry finite. */
function clampNumber(value: number, min: number, max: number) {
  return Math.min(Math.max(Number.isFinite(value) ? value : min, min), max);
}

/** Returns a safe confidence fraction for display when an OCR backend reports malformed data. */
function clampConfidence(value: number) {
  return clampNumber(value, 0, 1);
}

/** Reads a browser File as a base64 data URL for the image commands. */
function readFileAsDataUrl(file: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const value = reader.result;
      if (typeof value === "string" && value.trim()) {
        resolve(value);
      } else {
        reject(new Error("无法读取图片内容"));
      }
    };
    reader.onerror = () => reject(reader.error ?? new Error("读取图片失败"));
    reader.onabort = () => reject(new Error("读取图片已取消"));
    reader.readAsDataURL(file);
  });
}

/** Resolves intrinsic image dimensions so the full image can be passed as an OCR region. */
function readImageDimensions(dataUrl: string): Promise<{ width: number; height: number }> {
  return new Promise((resolve, reject) => {
    const image = new Image();
    image.onload = () => {
      if (image.naturalWidth <= 0 || image.naturalHeight <= 0) {
        reject(new Error("图片尺寸无效"));
        return;
      }
      resolve({ width: image.naturalWidth, height: image.naturalHeight });
    };
    image.onerror = () => reject(new Error("无法解析图片"));
    image.src = dataUrl;
  });
}

/** 用本地语言推断选择系统听写区域，独立于服务端翻译的自动检测。 */
function nativeVoiceInputLocaleForLanguage(sourceLang: string, sourceText: string, uiLanguage?: string) {
  const resolvedLang = sourceText.trim() || sourceLang !== AUTO_SOURCE_LANG
    ? resolveSourceSpeechLang(sourceText, sourceLang)
    : sourceLang;
  switch (resolvedLang) {
    case "zh_cn":
      return "zh-CN";
    case "zh_tw":
      return "zh-TW";
    case "ja":
      return "ja-JP";
    case "ko":
      return "ko-KR";
    case "en":
      return "en-US";
    case "fr":
      return "fr-FR";
    case "de":
      return "de-DE";
    case "es":
      return "es-ES";
    case "it":
      return "it-IT";
    case "pt":
      return "pt-PT";
    case "ru":
      return "ru-RU";
    default:
      return uiLanguage === "en" ? "en-US" : "zh-CN";
  }
}

/** 使用输入框的 UTF-16 索引取得选中文字，保留短语内部空白。 */
function selectedText(input: HTMLTextAreaElement) {
  return input.value.slice(input.selectionStart, input.selectionEnd).trim();
}
