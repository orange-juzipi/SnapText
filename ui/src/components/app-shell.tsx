import * as Popover from "@radix-ui/react-popover";
import { Outlet, useNavigate, useRouterState } from "@tanstack/react-router";
import { BookOpen, ChevronRight, History, Keyboard, PanelsTopLeft, ScanText, Settings2, Star } from "lucide-react";
import { useCallback, useEffect, useRef } from "react";
import { useConfigQuery, useUpdateConfigMutation } from "@/lib/queries";
import { labelsForLanguage } from "@/lib/labels";
import { AUTO_TARGET_LANG } from "@/lib/language";
import { errorMessage } from "@/lib/errors";
import { formatShortcutForPlatform } from "@/lib/shortcut";
import { visibleProvider } from "@/lib/translation-provider";
import { shouldTranslateOcr } from "@/lib/translation-task";
import { VocabularyEditorProvider } from "@/components/vocabulary-editor";
import { HistoryWriter } from "@/app/history-writer";
import { isCurrentOcrSession, type OcrSession } from "@/lib/ocr-session";
import { TabsLink, TabsNav } from "@/components/ui/tabs";
import { Toast, ToastClose, ToastDescription, ToastTitle, ToastViewport } from "@/components/ui/toast";
import { useWorkspaceState } from "@/app/workspace-state";
import { events } from "@/lib/api";
import { desktopPlatform, tauriListen } from "@/lib/tauri";
import type {
  HistoryRecord,
  OcrMode,
  OverlayOcrPayload,
  OverlayOcrStatusPayload,
  SelectionFailurePayload,
  SelectionTextPayload,
  TranslationResult,
} from "@/lib/types";

/** 协调页面导航和原生 OCR、划词事件，保持异步翻译的唯一所有权。 */
export function AppShell() {
  const navigate = useNavigate();
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const configQuery = useConfigQuery();
  const updateConfig = useUpdateConfigMutation();
  const labels = labelsForLanguage(configQuery.data?.ui.language);
  const workspace = useWorkspaceState();
  const pendingOcrRef = useRef<OcrSession | null>(null);
  const liveContextRef = useRef({ pathname, labels, auto: configQuery.data?.ui.auto_translate });
  liveContextRef.current = { pathname, labels, auto: configQuery.data?.ui.auto_translate };
  const {
    setOcrTextInput, setPinned, setResultSnapshot, setStatus, setOcrFailure,
    beginOcr, requestAutoTranslation, isTranslationCurrent, cancelTranslation, showError,
  } = workspace;

  // 开关可在设置页和工作台更改，返回工作台时仅处理新开启的自动翻译。
  const autoTranslateEnabled = configQuery.data?.ui.auto_translate;
  const previousAutoTranslateEnabled = useRef(autoTranslateEnabled);
  useEffect(() => {
    if (previousAutoTranslateEnabled.current === false && autoTranslateEnabled) requestAutoTranslation();
    previousAutoTranslateEnabled.current = autoTranslateEnabled;
  }, [autoTranslateEnabled, requestAutoTranslation]);

  /** 原生流程跳回首页时不重建监听器，也不使刚发出的翻译失效。 */
  const ensureWorkspaceRoute = useCallback(() => {
    // Capture and selection flows update the workspace panels, so surface them immediately.
    if (liveContextRef.current.pathname !== "/") {
      void navigate({ to: "/" });
    }
  }, [navigate]);

  /** 配置迁移与服务选择共用名单，避免把新增直连服务误改为云端。 */
  useEffect(() => {
    const config = configQuery.data;
    if (!config || updateConfig.isPending) return;

    const shouldUpdateTargetLang = !config.target_lang?.trim();
    const provider = visibleProvider(config.translator.provider);
    const shouldUpdateProvider = provider !== config.translator.provider;
    if (!shouldUpdateTargetLang && !shouldUpdateProvider) return;

    // Keep stale persisted desktop config aligned without changing explicit endpoint choices.
    updateConfig
      .mutateAsync({
        ...config,
        target_lang: shouldUpdateTargetLang ? AUTO_TARGET_LANG : config.target_lang,
        translator: {
          ...config.translator,
          provider,
        },
      })
      .catch((error) => {
        showError(errorMessage(error));
      });
  }, [configQuery.data, showError, updateConfig]);

  useEffect(() => {
    const unlisteners: Array<() => void> = [];
    let disposed = false;

    /** 异步注册成功时若已卸载，立即释放迟到的监听器。 */
    const register = (listener: Promise<() => void>) => {
      listener
        .then((unlisten) => {
          // Tauri listener registration is async. If React has already cleaned
          // this effect up, immediately detach the late listener so stale
          // handlers cannot emit old failure toasts after a newer success.
          if (disposed) {
            unlisten();
            return;
          }
          unlisteners.push(unlisten);
        })
        .catch((error) => {
          if (!disposed) showError(errorMessage(error));
        });
    };

    register(tauriListen<TranslationResult>(events.resultTranslation, (event) => {
      // A native image/overlay result supersedes any direct selection request still in flight.
      if (disposed) return;
      setResultSnapshot(event.payload);
      setStatus(liveContextRef.current.labels.regionTranslated);
    }));
    register(tauriListen<HistoryRecord>(events.resultSelection, (event) => {
      if (disposed) return;
      ensureWorkspaceRoute();
      // 原生划词结果也以历史记录格式返回，接收新结果时保留用户当前的语言选择。
      setResultSnapshot(event.payload);
      setStatus(liveContextRef.current.labels.textTranslated);
    }));
    register(tauriListen<SelectionTextPayload>(events.selectionText, (event) => {
      const sourceText = event.payload.text;
      if (disposed) return;
      ensureWorkspaceRoute();
      setOcrTextInput(sourceText, "selection", [], "translate", true);
      setStatus(liveContextRef.current.labels.selectionTextExtracted);
    }));
    register(tauriListen<SelectionFailurePayload>(events.resultSelectionFailed, (event) => {
      if (disposed) return;
      cancelTranslation();
      ensureWorkspaceRoute();
      showError(errorMessage(event.payload.message));
    }));
    register(tauriListen<OverlayOcrStatusPayload>(events.overlayOcrStarted, (event) => {
      if (disposed) return;
      const runId = beginOcr();
      pendingOcrRef.current = {
        sessionId: event.payload.session_id, runId,
        autoAtStart: liveContextRef.current.auto === true,
        mode: event.payload.mode_override,
      };
      ensureWorkspaceRoute();
      setStatus(liveContextRef.current.labels.ocrSelectedRegion);
    }));
    register(tauriListen<OverlayOcrStatusPayload>(events.overlayOcrFailed, (event) => {
      const pending = pendingOcrRef.current;
      if (disposed || !pending || !isCurrentOcrSession(pending, event.payload.session_id, isTranslationCurrent)) return;
      pendingOcrRef.current = null;
      cancelTranslation();
      if (event.payload.message) {
        setOcrFailure({ source: "screenshot", message: errorMessage(event.payload.message), mode: screenshotMode(pending.mode) });
      }
    }));
    register(tauriListen<OverlayOcrPayload>(events.overlayOcr, (event) => {
      const pending = pendingOcrRef.current;
      if (disposed || !pending || !isCurrentOcrSession(pending, event.payload.session_id, isTranslationCurrent)) return;
      pendingOcrRef.current = null;
      const { result, translate_after_ocr, mode_override } = event.payload;
      // 旧版本只传最终结果，新版还传递本次是否明确指定模式。
      const mode = screenshotMode(mode_override === undefined ? translate_after_ocr : mode_override);
      const translate = translate_after_ocr && shouldTranslateOcr(mode, pending.autoAtStart === true, liveContextRef.current.auto === true);
      setOcrTextInput(result.source_text, "screenshot", result.text_lines, mode, translate);
      setStatus(liveContextRef.current.labels.ocrTextExtracted);
    }));
    register(tauriListen<boolean>(events.resultWindowState, (event) => {
      if (disposed) return;
      setPinned(Boolean(event.payload));
    }));
    return () => {
      // Disposed guards reject work from this listener generation without cancelling another owner's request.
      disposed = true;
      pendingOcrRef.current = null;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, [
    beginOcr, isTranslationCurrent, cancelTranslation, ensureWorkspaceRoute, setPinned,
    setOcrTextInput, setOcrFailure, setResultSnapshot, setStatus, showError,
  ]);

  return (
    <div className="desktop-shell">
      <aside className="navigation-rail">
        <div className="rail-brand" aria-label="SnapText">
          <span className="brand-symbol" aria-hidden="true"><ScanText size={22} /></span>
          <span className="brand-name">SnapText</span>
        </div>
        <TabsNav aria-label={labels.mainNavigation}>
          <TabsLink to="/" label={labels.workspaceNav}>
            <PanelsTopLeft size={18} aria-hidden="true" />
          </TabsLink>
          <TabsLink to="/history" label={labels.history}>
            <History size={18} aria-hidden="true" />
          </TabsLink>
          <TabsLink to="/favorites" label={labels.favorites}>
            <Star size={18} aria-hidden="true" />
          </TabsLink>
          <TabsLink to="/vocabulary" label={labels.vocabulary}>
            <BookOpen size={18} aria-hidden="true" />
          </TabsLink>
          <div className="rail-bottom">
            {configQuery.data && (
              <Popover.Root>
                <Popover.Trigger asChild>
                  <button className="rail-link" type="button" aria-label={labels.settingsHotkeys} title={labels.settingsHotkeys}>
                    <Keyboard size={18} aria-hidden="true" /><span>{labels.settingsHotkeys}</span>
                  </button>
                </Popover.Trigger>
                <Popover.Portal>
                  <Popover.Content className="desk-popover shortcut-popover" side="right" align="end" sideOffset={10} collisionPadding={12} aria-label={labels.settingsHotkeys}>
                    <h3>{labels.settingsHotkeys}</h3>
                    <dl>
                      <ShortcutRow label={labels.sourceScreenshot} shortcut={configQuery.data.hotkeys.screenshot} />
                      <ShortcutRow label={labels.sourceSelection} shortcut={configQuery.data.hotkeys.selection} />
                    </dl>
                    <Popover.Close asChild>
                      <button className="shortcut-edit" type="button" onClick={() => void navigate({ to: "/settings", hash: "hotkeys" })}>
                        {labels.editHotkeys}<ChevronRight size={14} aria-hidden="true" />
                      </button>
                    </Popover.Close>
                  </Popover.Content>
                </Popover.Portal>
              </Popover.Root>
            )}
            <TabsLink to="/settings" label={labels.settings}>
              <Settings2 size={18} aria-hidden="true" />
            </TabsLink>
          </div>
        </TabsNav>
      </aside>
      <main className="desktop-content">
        <HistoryWriter>
          <VocabularyEditorProvider><Outlet /></VocabularyEditorProvider>
        </HistoryWriter>
      </main>
      <ToastViewport>
        {workspace.toasts.map((toast) => (
          <Toast key={toast.id} className="relative pr-10" variant={toast.variant}>
            <ToastTitle>{toast.title || labels.operationFailed}</ToastTitle>
            {toast.description ? <ToastDescription>{toast.description}</ToastDescription> : null}
            <ToastClose onClick={() => workspace.dismissToast(toast.id)} />
          </Toast>
        ))}
      </ToastViewport>
    </div>
  );
}

/** 将截图会话中的可选布尔值映射到工作台模式。 */
function screenshotMode(value?: boolean | null): OcrMode {
  if (value == null) return "follow";
  return value ? "translate" : "only";
}

const MAC_KEY_SYMBOLS: Record<string, string> = {
  Command: "⌘", Option: "⌥", Control: "⌃", Shift: "⇧", Return: "↵",
};

/** 从已保存的热键生成键帽，与设置页共用平台键名。 */
function ShortcutRow({ label, shortcut }: {
  /** 原生快捷操作的名称。 */
  label: string;
  /** 原生配置返回的按键组合。 */
  shortcut: string;
}) {
  const platform = desktopPlatform();
  const description = formatShortcutForPlatform(shortcut, platform);
  return (
    <div className="shortcut-row">
      <dt>{label}</dt>
      <dd title={description} aria-label={description}>
        {description.split("+").map((key, index) => (
          <kbd aria-hidden="true" key={index}>{platform === "macos" ? MAC_KEY_SYMBOLS[key] ?? key : key}</kbd>
        ))}
      </dd>
    </div>
  );
}
