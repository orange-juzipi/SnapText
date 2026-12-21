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
  ScanLine,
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
  publishResultSnapshot,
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
import { errorMessage } from "@/lib/errors";
import { isSpeechSupported, speakText, stopSpeech } from "@/lib/speech";
import {
  useConfigQuery,
  usePinResultMutation,
  useTranslateImageMutation,
  useTranslateTextMutation,
  useUpdateConfigMutation,
} from "@/lib/queries";
import { copyText, desktopPlatform, tauriListen } from "@/lib/tauri";
import type {
  ImagePreprocessOptions,
  Region,
  TextLine,
  VoiceInputPartialPayload,
} from "@/lib/types";
import { runTranslationTask, translationContext } from "@/lib/translation-task";
import { useWorkspaceState } from "@/app/workspace-state";
import { ProviderDialog } from "@/components/provider-settings";
import { mergeProviderConfig, sanitizeProviderConfig } from "@/lib/translation-provider";
import { DictionaryPanel } from "@/components/dictionary-panel";
import { ImageAttachment, ImagePickerButton, type ImageInput } from "@/components/image-import";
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
/** Stores the temporary selection drawn over an imported image preview. */
type ImageCropSelection = {
  /** Left edge in preview CSS pixels. */
  x: number;
  /** Top edge in preview CSS pixels. */
  y: number;
  /** Selection width in preview CSS pixels. */
  width: number;
  /** Selection height in preview CSS pixels. */
  height: number;
};

/** Stores the pointer origin while the user drags an image crop. */
type ImageCropDrag = {
  /** Pointer x coordinate relative to the preview surface. */
  startX: number;
  /** Pointer y coordinate relative to the preview surface. */
  startY: number;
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

/** Coordinates text, image, and speech interactions for the main translation workspace. */
export function WorkspacePage() {
  const usesCloudOcr = desktopPlatform() !== "macos";
  const configQuery = useConfigQuery();
  const cloudFallback = !usesCloudOcr && configQuery.data?.ocr.cloud_fallback === true;
  const labels = labelsForLanguage(configQuery.data?.ui.language);
  const workspace = useWorkspaceState();

  const translateTextMutation = useTranslateTextMutation();
  const translateImageMutation = useTranslateImageMutation();
  const updateConfigMutation = useUpdateConfigMutation();
  const pinMutation = usePinResultMutation();
  const [speechPreparing, setSpeechPreparing] = useState(false);
  const [activeSpeechKey, setActiveSpeechKey] = useState<string | null>(null);
  const [voiceInputActive, setVoiceInputActive] = useState(false);
  const [voiceInputAvailable, setVoiceInputAvailable] = useState(false);
  const [voiceInputStopping, setVoiceInputStopping] = useState(false);
  const [providerDialogOpen, setProviderDialogOpen] = useState(false);
  const [providerSaveError, setProviderSaveError] = useState("");
  const [imageInput, setImageInput] = useState<ImageInput | null>(null);
  const [imageProcessing, setImageProcessing] = useState(false);
  const [imageCrop, setImageCrop] = useState<Region | null>(null);
  const [imageCropSelection, setImageCropSelection] = useState<ImageCropSelection | null>(null);
  const [imageCropDrag, setImageCropDrag] = useState<ImageCropDrag | null>(null);
  const [imagePreprocess, setImagePreprocess] = useState<ImagePreprocessOptions>(DEFAULT_IMAGE_PREPROCESS);
  const [imageViewerOpen, setImageViewerOpen] = useState(false);
  const [imageSettingsOpen, setImageSettingsOpen] = useState(false);
  const [ocrReviewOpen, setOcrReviewOpen] = useState(false);
  const [translationError, setTranslationError] = useState("");
  const [failedTranslation, setFailedTranslation] = useState<{
    /** Source text used by the failed request. */
    sourceText: string;
    /** Resolved source language used by the failed request. */
    sourceLang: string;
    /** Resolved target language used by the failed request. */
    targetLang: string;
  } | null>(null);
  const [draggingFile, setDraggingFile] = useState(false);
  const imageLoadIdRef = useRef(0);
  const imageCropSelectionBeforeDragRef = useRef<ImageCropSelection | null>(null);
  const sourceTextareaRef = useRef<HTMLTextAreaElement | null>(null);
  // 普通关闭时返回校对按钮，选择某行后则把键盘交给原文编辑器。
  const reviewReturnFocusRef = useRef<HTMLButtonElement | HTMLTextAreaElement | null>(null);
  const voiceInputActiveRef = useRef(false);
  const voiceInputBaseTextRef = useRef("");
  const voiceInputDraftRef = useRef("");
  const textInputRef = useRef(workspace.textInput);
  const autoTranslatingRef = useRef(false);
  const [autoRequestSettled, setAutoRequestSettled] = useState(0);
  const mountedRef = useRef(false);
  const skipNextAutoTranslateRef = useRef(false);
  const autoTranslatePendingRef = useRef<{
    /** Source text waiting for an active request to settle. */
    sourceText: string;
    /** Resolved source language for the queued request. */
    sourceLang: string;
    /** Resolved target language for the queued request. */
    targetLang: string;
  } | null>(null);
  const lastAutoTranslatedKeyRef = useRef("");
  const translationRunIdRef = useRef(0);
  const detectedSourceLang = detectSourceLang(workspace.textInput);
  const sourceSpeechLang = resolveSourceSpeechLang(workspace.textInput, workspace.sourceLang);
  const speechReady =
    Boolean(configQuery.data) && isSpeechSupported(configQuery.data?.speech);
  const hasSourceText = Boolean(workspace.textInput.trim());
  const hasTranslationText = Boolean(workspace.snapshot.result.trim());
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
    workspace.snapshot.textLines.length > 0 && workspace.snapshot.sourceText !== workspace.textInput,
  );
  const canSwapTranslation = Boolean(
    workspace.textInput.trim() &&
      workspace.snapshot.result.trim() &&
      !workspace.ocrLoading &&
      !workspace.translating &&
      !translateTextMutation.isPending,
  );
  const autoTranslateEnabled = configQuery.data?.ui.auto_translate ?? true;
  const showTranslateButton = !autoTranslateEnabled || workspace.snapshot.requiresReview;
  const translationUnavailable = !hasSourceText || workspace.ocrLoading || workspace.translating || translateTextMutation.isPending;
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
    textInputRef.current = workspace.textInput;
  }, [workspace.textInput]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      autoTranslatePendingRef.current = null;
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
    if (!failedTranslation) return;
    const sourceText = workspace.textInput.trim();
    const sourceLang = resolveSourceLang(sourceText, workspace.sourceLang) ?? AUTO_SOURCE_LANG;
    const targetLang = resolveTargetLang(sourceText, workspace.targetLang);
    if (autoTranslateKey(sourceText, sourceLang, targetLang) === autoTranslateKey(failedTranslation.sourceText, failedTranslation.sourceLang, failedTranslation.targetLang)) return;
    // A new source or language pair invalidates the old retry action and its error message.
    setFailedTranslation(null);
    setTranslationError("");
  }, [failedTranslation, workspace.textInput, workspace.sourceLang, workspace.targetLang]);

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

  useEffect(() => {
    voiceInputActiveRef.current = voiceInputActive;
  }, [voiceInputActive]);

  useEffect(() => {
    return () => {
      if (voiceInputActiveRef.current) {
        void stopNativeVoiceInput().catch(() => undefined);
      }
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void tauriListen<VoiceInputPartialPayload>(events.voiceInputPartial, (event) => {
      if (!voiceInputActiveRef.current) return;
      applyVoiceInputPartial(event.payload.text);
    }).then((cleanup) => {
      if (disposed) {
        cleanup();
      } else {
        unlisten = cleanup;
      }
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

  // 输入、译文或记录切换会废弃旧音频；离开主页面时同样清理。
  useEffect(() => {
    stopSpeech();
    setActiveSpeechKey(null);
    return () => stopSpeech();
  }, [workspace.textInput, workspace.snapshot.sourceText, workspace.snapshot.result]);

  useEffect(() => {
    if (workspace.ocrLoading) {
      autoTranslatePendingRef.current = null;
      return;
    }
    if (workspace.snapshot.requiresReview) {
      autoTranslatePendingRef.current = null;
      // OCR-only flows deliberately wait for a user edit or an explicit translate action.
      return;
    }
    if (skipNextAutoTranslateRef.current) {
      // OCR-only mode intentionally leaves the recognized text for manual review.
      skipNextAutoTranslateRef.current = false;
      return;
    }
    if (!autoTranslateEnabled) {
      autoTranslatePendingRef.current = null;
      if (!autoTranslateEnabled && workspace.snapshot.sourceText.trim() !== workspace.textInput.trim()) {
        workspace.clearTranslation();
      }
      return;
    }
    const sourceText = workspace.textInput.trim();
    if (!sourceText) {
      autoTranslatePendingRef.current = null;
      lastAutoTranslatedKeyRef.current = "";
      workspace.clearTranslation();
      return;
    }
    const sourceLang = resolveSourceLang(sourceText, workspace.sourceLang) ?? AUTO_SOURCE_LANG;
    const targetLang = resolveTargetLang(sourceText, workspace.targetLang);
    const requestKey = autoTranslateKey(sourceText, sourceLang, targetLang);
    if (requestKey === lastAutoTranslatedKeyRef.current) return;

    const timeout = window.setTimeout(() => {
      void runAutoTranslate(sourceText, sourceLang, targetLang);
    }, AUTO_TRANSLATE_DEBOUNCE_MS);

    return () => window.clearTimeout(timeout);
  }, [autoTranslateEnabled, workspace.ocrLoading, workspace.snapshot.requiresReview, workspace.sourceLang, workspace.targetLang, workspace.textInput]);

  useEffect(() => {
    const sourceText = workspace.snapshot.sourceText.trim();
    if (!workspace.snapshot.result.trim() || sourceText !== workspace.textInput.trim()) return;
    const sourceLang = resolveSourceLang(sourceText, workspace.sourceLang) ?? AUTO_SOURCE_LANG;
    const targetLang = resolveTargetLang(sourceText, workspace.snapshot.targetLang);
    lastAutoTranslatedKeyRef.current = autoTranslateKey(sourceText, sourceLang, targetLang);
  }, [
    workspace.snapshot.result,
    workspace.snapshot.sourceText,
    workspace.snapshot.targetLang,
    workspace.textInput,
  ]);

  useEffect(() => {
    if (workspace.translating || translateTextMutation.isPending || autoTranslatingRef.current) return;
    const pending = autoTranslatePendingRef.current;
    if (!pending) return;
    autoTranslatePendingRef.current = null;
    if (!autoTranslateEnabled || workspace.ocrLoading || workspace.snapshot.requiresReview) return;
    const sourceText = workspace.textInput.trim();
    const sourceLang = resolveSourceLang(sourceText, workspace.sourceLang) ?? AUTO_SOURCE_LANG;
    const targetLang = resolveTargetLang(sourceText, workspace.targetLang);
    if (autoTranslateKey(sourceText, sourceLang, targetLang) !== autoTranslateKey(pending.sourceText, pending.sourceLang, pending.targetLang)) return;
    // 使用本次渲染的状态启动队列，避免旧 Promise 闭包永久保留 isPending=true。
    void runAutoTranslate(pending.sourceText, pending.sourceLang, pending.targetLang);
  }, [autoRequestSettled, autoTranslateEnabled, translateTextMutation.isPending, workspace.translating, workspace.ocrLoading, workspace.snapshot.requiresReview, workspace.textInput, workspace.sourceLang, workspace.targetLang]);

  /** Applies a translation only while its input and language context are still current. */
  async function runTranslateText(sourceText: string, sourceLang: string, targetLang: string, mode: "manual" | "auto") {
    const runId = workspace.beginTranslation();
    translationRunIdRef.current = runId;
    setTranslationError("");
    setFailedTranslation(null);
    await runTranslationTask({
      id: runId,
      isCurrent: (id) => mountedRef.current && workspace.isTranslationCurrent(id),
      run: () => translateTextMutation.mutateAsync({
        sourceText,
        sourceLang,
        targetLang,
        ...translationContext(workspace.snapshot, sourceText),
        requestId: crypto.randomUUID(),
      }),
      apply: (record) => {
        lastAutoTranslatedKeyRef.current = autoTranslateKey(sourceText, sourceLang, targetLang);
        workspace.setTranslationResultOnly(record);
        void publishResultSnapshot(record).catch(() => undefined);
        workspace.setStatus(labels.textTranslated);
      },
      fail: (error) => {
        const message = errorMessage(error);
        setTranslationError(message);
        setFailedTranslation({ sourceText, sourceLang, targetLang });
        if (mode === "manual") workspace.showError(message);
        else workspace.setStatus(message);
      },
      finish: () => workspace.finishTranslation(runId),
    });
  }

  /** Serializes automatic requests and keeps only the latest pending input. */
  async function runAutoTranslate(sourceText: string, sourceLang: string, targetLang: string) {
    const requestKey = autoTranslateKey(sourceText, sourceLang, targetLang);
    if (requestKey === lastAutoTranslatedKeyRef.current) return;
    if (autoTranslatingRef.current || workspace.translating || translateTextMutation.isPending) {
      autoTranslatePendingRef.current = { sourceText, sourceLang, targetLang };
      return;
    }

    autoTranslatingRef.current = true;
    autoTranslatePendingRef.current = null;
    try {
      await runTranslateText(sourceText, sourceLang, targetLang, "auto");
    } finally {
      autoTranslatingRef.current = false;
      // 编辑输入可能提前结束可见 loading，仍需在原 IPC 完成后唤醒最新队列。
      if (mountedRef.current) setAutoRequestSettled((version) => version + 1);
    }
  }

  /** Translates the currently selected source text and resolved language pair. */
  async function handleTranslateText() {
    const sourceText = workspace.textInput.trim();
    if (!sourceText) {
      workspace.showError(labels.textInputRequired);
      return;
    }
    const sourceLang = resolveSourceLang(sourceText, workspace.sourceLang) ?? AUTO_SOURCE_LANG;
    const targetLang = resolveTargetLang(sourceText, workspace.targetLang);
    autoTranslatePendingRef.current = null;
    await runTranslateText(sourceText, sourceLang, targetLang, "manual");
  }

  /** Cancels the visible translation request and invalidates its eventual response. */
  function handleCancelTranslation() {
    if (!workspace.translating) return;
    autoTranslatePendingRef.current = null;
    workspace.cancelTranslation();
    setTranslationError("");
    setFailedTranslation(null);
    workspace.setStatus(labels.translationCancelled);
  }

  /** Retries the last failed translation with the same resolved language pair. */
  function handleRetryTranslation() {
    if (!failedTranslation || translateTextMutation.isPending) return;
    void runTranslateText(
      failedTranslation.sourceText,
      failedTranslation.sourceLang,
      failedTranslation.targetLang,
      "manual",
    );
  }

  /** Reads an image file, validates its MIME type, and stores a preview payload. */
  async function loadImageFile(file: File, translateAfterLoad = false) {
    if (imageProcessing) return;
    if (!file.type || !["image/png", "image/jpeg", "image/webp"].includes(file.type)) {
      workspace.showError(labels.unsupportedImageType);
      return;
    }
    if (file.size > 25 * 1024 * 1024) {
      workspace.showError(labels.imageTooLarge);
      return;
    }

    const loadId = ++imageLoadIdRef.current;
    try {
      const dataUrl = await readFileAsDataUrl(file);
      const dimensions = await readImageDimensions(dataUrl);
      if (loadId !== imageLoadIdRef.current) return;
      const nextImageInput: ImageInput = {
        dataUrl,
        width: dimensions.width,
        height: dimensions.height,
        name: file.name || labels.imageFileName,
      };
      setImageInput(nextImageInput);
      setImageCrop(null);
      setImageCropSelection(null);
      setImageViewerOpen(false);
      setImageSettingsOpen(false);
      imageCropSelectionBeforeDragRef.current = null;
      workspace.setStatus(labels.imageLoaded);
      if (translateAfterLoad) {
        // The newly loaded image has no crop yet; pass the explicit override before React commits state.
        void handleImageProcess(true, nextImageInput, null);
      }
    } catch (error) {
      if (loadId !== imageLoadIdRef.current) return;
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

  /** Accepts an image pasted from the system clipboard without swallowing text paste. */
  function handleImagePaste(event: React.ClipboardEvent<HTMLElement>) {
    const file = Array.from(event.clipboardData.files).find((candidate) => candidate.type.startsWith("image/"));
    if (!file) return;
    event.preventDefault();
    // 只有确认使用纯本机 OCR 时才直接处理粘贴内容，可能上传时先允许用户裁剪。
    void loadImageFile(file, !usesCloudOcr && configQuery.data?.ocr.cloud_fallback === false);
  }

  /** Starts a bounded crop gesture on the imported image preview. */
  function handleImageCropPointerDown(event: React.PointerEvent<HTMLDivElement>) {
    if (!imageInput || imageProcessing || event.button !== 0 || !event.isPrimary) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    const point = imagePreviewPoint(event);
    imageCropSelectionBeforeDragRef.current = imageCropSelection;
    setImageCropDrag({ startX: point.x, startY: point.y });
    setImageCropSelection({ x: point.x, y: point.y, width: 0, height: 0 });
  }

  /** Updates the visible crop rectangle while the pointer is held down. */
  function handleImageCropPointerMove(event: React.PointerEvent<HTMLDivElement>) {
    if (!imageInput || !imageCropDrag) return;
    const point = imagePreviewPoint(event);
    setImageCropSelection(
      imageSelectionFromPoints(imageCropDrag.startX, imageCropDrag.startY, point.x, point.y),
    );
  }

  /** Commits the preview rectangle as source-image pixels for the OCR command. */
  function handleImageCropPointerUp(event: React.PointerEvent<HTMLDivElement>) {
    if (!imageInput || !imageCropDrag) return;
    const point = imagePreviewPoint(event);
    const selection = imageSelectionFromPoints(imageCropDrag.startX, imageCropDrag.startY, point.x, point.y);
    setImageCropDrag(null);
    setImageCropSelection(selection);
    const region = imageSelectionToRegion(selection, imageInput.width, imageInput.height, event.currentTarget);
    if (!region) {
      setImageCropSelection(imageCropSelectionBeforeDragRef.current);
      imageCropSelectionBeforeDragRef.current = null;
      if (selection.width >= 1 || selection.height >= 1) {
        workspace.setStatus(labels.selectedRegionTooSmall);
      }
      return;
    }
    setImageCrop(region);
    imageCropSelectionBeforeDragRef.current = null;
    workspace.setStatus(labels.imageCropReady);
  }

  /** Restores the last committed crop when a pointer gesture is cancelled. */
  function handleImageCropPointerCancel() {
    setImageCropDrag(null);
    setImageCropSelection(imageCropSelectionBeforeDragRef.current);
    imageCropSelectionBeforeDragRef.current = null;
  }

  /** Clears a previously selected image crop without removing the image input. */
  function handleClearImageCrop() {
    setImageCrop(null);
    setImageCropSelection(null);
    imageCropSelectionBeforeDragRef.current = null;
    workspace.setStatus(labels.imageCropCleared);
  }

  /** Runs OCR on the selected image or sends it through the full image pipeline. */
  async function handleImageProcess(
    translateAfterOcr: boolean,
    inputOverride?: ImageInput,
    cropOverride?: Region | null,
  ) {
    const input = inputOverride ?? imageInput;
    if (!input || imageProcessing) return;
    const runId = workspace.beginTranslation();
    translationRunIdRef.current = runId;
    setImageProcessing(true);
    workspace.setOcrLoading(true);
    // OCR-only 模式仍拥有任务代次，但不显示翻译阶段的加载提示。
    if (!translateAfterOcr) workspace.setTranslating(false);
    workspace.setStatus(labels.imageProcessing);
    const crop = cropOverride === undefined ? imageCrop : cropOverride;
    const bbox = crop ?? { x: 0, y: 0, width: input.width, height: input.height };
    const isCurrent = (id: number) => mountedRef.current && workspace.isTranslationCurrent(id);
    try {
      if (translateAfterOcr) {
        await runTranslationTask({
          id: runId,
          isCurrent,
          run: () => translateImageMutation.mutateAsync({
            base64Png: input.dataUrl,
            bbox,
            preprocessOptions: imagePreprocess,
            targetLang: workspace.targetLang,
            sourceLang: resolveSourceLang("", workspace.sourceLang),
            requestId: crypto.randomUUID(),
          }),
          apply: (result) => {
            lastAutoTranslatedKeyRef.current = autoTranslateKey(result.source_text.trim(), resolveSourceLang(result.source_text, workspace.sourceLang) ?? AUTO_SOURCE_LANG, result.target_lang);
            workspace.setResultFromTranslation(result);
            void publishResultSnapshot(result).catch(() => undefined);
            workspace.setStatus(labels.imageTranslated);
            setImageSettingsOpen(false);
          },
          fail: (error) => workspace.showError(errorMessage(error)),
          finish: () => workspace.finishTranslation(runId),
        });
      } else {
        await runTranslationTask({
          id: runId,
          isCurrent,
          run: () => ocrImageRegion(input.dataUrl, bbox, imagePreprocess),
          apply: (result) => {
            skipNextAutoTranslateRef.current = true;
            workspace.setOcrTextInput(result.source_text, "image", result.text_lines, true);
            workspace.setStatus(labels.imageOcrReady);
            setImageSettingsOpen(false);
          },
          fail: (error) => workspace.showError(errorMessage(error)),
          finish: () => workspace.finishTranslation(runId),
        });
      }
    } finally {
      // 这里只释放本页的按钮；全局加载状态必须由任务代次保护。
      if (mountedRef.current) setImageProcessing(false);
    }
  }

  /** Clears the selected image while retaining any text the user has already edited. */
  function handleRemoveImage() {
    imageLoadIdRef.current += 1;
    setImageInput(null);
    setImageCrop(null);
    setImageCropSelection(null);
    setImageViewerOpen(false);
    setImageSettingsOpen(false);
    imageCropSelectionBeforeDragRef.current = null;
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

  /** Selects one low-confidence OCR line in the editable source textarea. */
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
  async function handleStartOverlay() {
    try {
      await startScreenshotOverlay();
      workspace.setStatus(labels.startOverlay);
    } catch (error) {
      if (isScreenshotSelectionCancelled(error)) {
        workspace.setStatus(labels.ready);
        return;
      }
      workspace.showError(errorMessage(error));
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
    const nextSourceRequestLang = resolveSourceLang(nextTextInput, nextSourceLang) ?? AUTO_SOURCE_LANG;
    stopSpeech();
    setActiveSpeechKey(null);
    void stopVoiceInput(false);
    autoTranslatePendingRef.current = null;
    lastAutoTranslatedKeyRef.current = autoTranslateKey(nextTextInput, nextSourceRequestLang, nextTargetLang);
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

  async function handleToggleVoiceInput() {
    if (voiceInputActive) {
      await stopVoiceInput(true);
      return;
    }
    if (!voiceInputAvailable) {
      workspace.showError(labels.voiceInputUnsupported);
      return;
    }

    stopSpeech();
    setActiveSpeechKey(null);
    voiceInputBaseTextRef.current = textInputRef.current;
    voiceInputDraftRef.current = "";

    try {
      await startNativeVoiceInput(nativeVoiceInputLocaleForLanguage(
        workspace.sourceLang,
        workspace.textInput,
        configQuery.data?.ui.language,
      ));
      setVoiceInputActive(true);
      workspace.setStatus(labels.voiceInputListening);
    } catch (error) {
      setVoiceInputActive(false);
      workspace.showError(errorMessage(error));
    }
  }

  async function stopVoiceInput(appendResult: boolean) {
    if (!voiceInputActiveRef.current) {
      setVoiceInputActive(false);
      return;
    }
    try {
      setVoiceInputStopping(true);
      if (appendResult) workspace.setStatus(labels.voiceInputRecognizing);
      const result = await stopNativeVoiceInput();
      if (appendResult && result.text.trim() && !voiceInputDraftRef.current.trim()) {
        applyVoiceInputPartial(result.text);
      }
      if (appendResult && textInputRef.current.trim()) {
        workspace.setStatus(labels.voiceInputCompleted);
      } else {
        workspace.setStatus(labels.ready);
      }
    } catch (error) {
      if (appendResult) workspace.showError(errorMessage(error));
    } finally {
      setVoiceInputActive(false);
      voiceInputActiveRef.current = false;
      voiceInputBaseTextRef.current = "";
      voiceInputDraftRef.current = "";
      setVoiceInputStopping(false);
    }
  }

  function applyVoiceInputPartial(transcript: string) {
    const normalizedTranscript = transcript.trim();
    if (!normalizedTranscript) return;
    voiceInputDraftRef.current = normalizedTranscript;
    const nextText = appendRecognizedText(voiceInputBaseTextRef.current, normalizedTranscript);
    textInputRef.current = nextText;
    workspace.setTextInput(nextText);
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
      await pinMutation.mutateAsync({
        source: workspace.snapshot.sourceKind,
        source_text: workspace.snapshot.sourceText || workspace.textInput,
        translated_text: workspace.snapshot.result,
        target_lang: workspace.snapshot.targetLang || workspace.targetLang,
        dictionary_entries: workspace.snapshot.dictionaryEntries,
      });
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
          <ImagePickerButton labels={labels} busy={imageProcessing} onFile={loadImageFile} />
          <Button className="capture-action" variant="primary" onClick={handleStartOverlay}>
            <ScanLine size={17} aria-hidden="true" />{labels.screenshotAction}
          </Button>
        </div>
      </header>
      {imageInput && (
        <ImageAttachment
          image={imageInput}
          labels={labels}
          previewFilter={`${imagePreprocess.grayscale ? "grayscale(1) " : ""}contrast(${imagePreprocess.contrast})`}
          busy={imageProcessing}
          settingsOpen={imageSettingsOpen}
          processLabel={usesCloudOcr ? labels.cloudImageTranslate : cloudFallback ? labels.fallbackImageTranslate : labels.imageOcrAndTranslate}
          onPreview={() => setImageViewerOpen(true)}
          onProcess={() => void handleImageProcess(true)}
          onSettings={() => setImageSettingsOpen(true)}
        />
      )}
      <div className="editor-spread">
        {draggingFile && !imageProcessing && (
          <div className="desk-drop-overlay" role="status"><ImagePlus size={28} aria-hidden="true" />{labels.imageDropAction}</div>
        )}
        <section className="editor-pane" aria-labelledby="source-title">
          <header className="pane-heading">
            <div className="pane-title-group">
              <h2 id="source-title">{labels.sourceText}</h2>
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
              onKeyDown={(event) => {
                // Shift+Enter 保留换行；输入法正在组词时由系统处理回车。
                if (event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing) return;
                event.preventDefault();
                if (!workspace.translating && !translateTextMutation.isPending) void handleTranslateText();
              }}
              placeholder={workspace.ocrLoading ? labels.ocrSelectedRegion : labels.textInputPlaceholder}
              disabled={workspace.ocrLoading}
            />
            {workspace.ocrLoading ? (
              // OCR happens outside the main window, so the source input needs its own busy state.
              <div className="workspace-textarea-loading" aria-live="polite">
                <div className="workspace-loading-message">
                  <LoaderCircle size={18} aria-hidden="true" />
                  <span>{labels.ocrSelectedRegion}</span>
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
              {voiceInputAvailable && (
                <IconTooltipButton
                  disabled={workspace.translating || workspace.ocrLoading || voiceInputStopping}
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
            <h2 id="translation-title">{labels.translationText}</h2>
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
              readOnly
            />
            {!workspace.translating && !hasTranslationText && !translationError && (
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
            {!workspace.translating && translationError && failedTranslation ? (
              <div className="workspace-translation-error" role="alert">
                <span>{translationError}</span>
                <IconTooltipButton
                  disabled={translateTextMutation.isPending}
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
            labels={labels}
            onSpeakEntry={(entry, key) => handleSpeak(entry.headword, "en", key, undefined, entry.audio_url)}
          />
          <footer className="pane-footer">
            <div className="pane-tools">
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
      <Dialog open={imageViewerOpen} onOpenChange={setImageViewerOpen}>
        <DialogContent className="workspace-image-viewer-dialog">
          <DialogHeader>
            <DialogTitle>{labels.viewImage}</DialogTitle>
          </DialogHeader>
          <div
            className="workspace-image-viewer-surface"
            style={{ aspectRatio: `${imageInput.width} / ${imageInput.height}` }}
            aria-label={labels.imageCropSurface}
            onPointerDown={handleImageCropPointerDown}
            onPointerMove={handleImageCropPointerMove}
            onPointerUp={handleImageCropPointerUp}
            onPointerCancel={handleImageCropPointerCancel}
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
              <span
                className="workspace-image-crop-selection"
                style={{
                  left: imageCropSelection.x,
                  top: imageCropSelection.y,
                  width: imageCropSelection.width,
                  height: imageCropSelection.height,
                }}
              />
            ) : null}
          </div>
          <p className="workspace-image-viewer-hint">{labels.imageCropHint}</p>
          <DialogFooter>
            {imageCrop ? (
              <Button
                disabled={imageProcessing}
                type="button"
                variant="ghost"
                onClick={handleClearImageCrop}
              >
                {labels.imageCropClear}
              </Button>
            ) : null}
            <Button type="button" variant="secondary" onClick={() => setImageViewerOpen(false)}>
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
                  disabled={imageProcessing}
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
                  disabled={imageProcessing}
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
                  disabled={imageProcessing}
                  onChange={(event) => setImagePreprocess((current) => ({
                    ...current,
                    contrast: Number(event.target.value),
                  }))}
                />
              </label>
              <label className="workspace-image-grayscale-control">
                <Checkbox
                  checked={imagePreprocess.grayscale}
                  disabled={imageProcessing}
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
                  disabled={imageProcessing}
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
                disabled={imageProcessing}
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
              disabled={imageProcessing}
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

function autoTranslateKey(sourceText: string, sourceLang: string, targetLang: string) {
  return `${sourceLang}\n${targetLang}\n${sourceText.trim()}`;
}

function visibleEnglishAccents(accents?: string[]): SpeechAccent[] {
  if (!accents) return ["american", "british"];
  return accents.filter((accent): accent is SpeechAccent => accent === "american" || accent === "british");
}

function appendRecognizedText(currentText: string, transcript: string) {
  const normalizedTranscript = transcript.trim();
  if (!normalizedTranscript) return currentText;
  const normalizedCurrent = currentText.trimEnd();
  if (!normalizedCurrent) return normalizedTranscript;
  // Keep voice dictation append-only so it does not overwrite typed or OCR source text.
  return `${normalizedCurrent}${sourceTextJoiner(normalizedCurrent, normalizedTranscript)}${normalizedTranscript}`;
}

function sourceTextJoiner(currentText: string, transcript: string) {
  const currentLast = Array.from(currentText).at(-1) ?? "";
  const transcriptFirst = Array.from(transcript).at(0) ?? "";
  if (isCjkCharacter(currentLast) && isCjkCharacter(transcriptFirst)) return "";
  if (/[\s([{（《「『]$/u.test(currentLast) || /^[,，.。!?！？;；:：)\]}）〉」』]/u.test(transcriptFirst)) return "";
  return " ";
}

function isCjkCharacter(value: string) {
  return /[\u3400-\u9fff]/u.test(value);
}

/** Converts a pointer event into coordinates relative to the image preview surface. */
function imagePreviewPoint(event: React.PointerEvent<HTMLDivElement>) {
  const surface = event.currentTarget;
  const surfaceRect = surface.getBoundingClientRect();
  const imageElement = surface.querySelector("img");
  const imageRect = imageElement?.getBoundingClientRect() ?? surfaceRect;
  const imageLeft = clampNumber(imageRect.left - surfaceRect.left, 0, surfaceRect.width);
  const imageTop = clampNumber(imageRect.top - surfaceRect.top, 0, surfaceRect.height);
  const imageRight = clampNumber(imageRect.right - surfaceRect.left, imageLeft, surfaceRect.width);
  const imageBottom = clampNumber(imageRect.bottom - surfaceRect.top, imageTop, surfaceRect.height);
  // Keep the crop gesture inside the rendered image when object-fit adds letterboxing.
  return {
    x: clampNumber(event.clientX - surfaceRect.left, imageLeft, imageRight),
    y: clampNumber(event.clientY - surfaceRect.top, imageTop, imageBottom),
  };
}

/** Creates a normalized preview rectangle regardless of drag direction. */
function imageSelectionFromPoints(startX: number, startY: number, endX: number, endY: number): ImageCropSelection {
  return {
    x: Math.min(startX, endX),
    y: Math.min(startY, endY),
    width: Math.abs(endX - startX),
    height: Math.abs(endY - startY),
  };
}

/** Maps a preview rectangle to intrinsic image pixels and rejects accidental clicks. */
function imageSelectionToRegion(
  selection: ImageCropSelection,
  imageWidth: number,
  imageHeight: number,
  surface: HTMLElement,
): Region | null {
  const surfaceRect = surface.getBoundingClientRect();
  const imageElement = surface.querySelector("img");
  const imageRect = imageElement?.getBoundingClientRect() ?? surfaceRect;
  const imageLeft = imageRect.left - surfaceRect.left;
  const imageTop = imageRect.top - surfaceRect.top;
  const imageRight = imageLeft + imageRect.width;
  const imageBottom = imageTop + imageRect.height;
  const clippedLeft = Math.max(selection.x, imageLeft);
  const clippedTop = Math.max(selection.y, imageTop);
  const clippedRight = Math.min(selection.x + selection.width, imageRight);
  const clippedBottom = Math.min(selection.y + selection.height, imageBottom);
  if (
    clippedRight - clippedLeft < 4 ||
    clippedBottom - clippedTop < 4 ||
    imageRect.width <= 0 ||
    imageRect.height <= 0
  ) return null;
  const left = clampNumber(Math.round((clippedLeft - imageLeft) * imageWidth / imageRect.width), 0, imageWidth);
  const top = clampNumber(Math.round((clippedTop - imageTop) * imageHeight / imageRect.height), 0, imageHeight);
  const right = clampNumber(Math.round((clippedRight - imageLeft) * imageWidth / imageRect.width), 0, imageWidth);
  const bottom = clampNumber(Math.round((clippedBottom - imageTop) * imageHeight / imageRect.height), 0, imageHeight);
  if (right <= left || bottom <= top) return null;
  return { x: left, y: top, width: right - left, height: bottom - top };
}

/** Clamps a numeric value while keeping preview geometry finite. */
function clampNumber(value: number, min: number, max: number) {
  return Math.min(Math.max(Number.isFinite(value) ? value : min, min), max);
}

/** Returns a safe confidence fraction for display when an OCR backend reports malformed data. */
function clampConfidence(value: number) {
  return clampNumber(value, 0, 1);
}

/** Finds the UTF-16 selection range for one OCR line using its aggregate line offset. */
function ocrLineSelectionRange(sourceText: string, lines: TextLine[], lineIndex: number) {
  if (lineIndex < 0 || lineIndex >= lines.length) return null;
  const sourceLines = sourceText.split(/\r?\n/);
  let offset = 0;

  for (let index = 0; index < lines.length; index += 1) {
    const sourceLine = sourceLines[index] ?? "";
    const lineText = lines[index]?.text ?? "";
    if (index === lineIndex) {
      if (!lineText) return null;
      const exactStart = sourceLine.indexOf(lineText);
      if (exactStart >= 0) {
        return { start: offset + exactStart, end: offset + exactStart + lineText.length };
      }

      // OCR output can differ only in whitespace after a platform normalizes line endings.
      const normalizedSource = sourceLine.replace(/\s+/g, " ").trim();
      const normalizedLine = lineText.replace(/\s+/g, " ").trim();
      const normalizedStart = normalizedSource.indexOf(normalizedLine);
      if (normalizedStart >= 0 && normalizedLine) {
        return { start: offset, end: offset + sourceLine.length };
      }
      return null;
    }
    offset += sourceLine.length + 1;
  }
  return null;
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
