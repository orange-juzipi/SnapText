import * as Tabs from "@radix-ui/react-tabs";
import { useNavigate, useRouterState } from "@tanstack/react-router";
import { desktopPlatform, type DesktopPlatform } from "@/lib/tauri";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  ExternalLink,
  Keyboard,
  MonitorCog,
  ServerCog,
  ShieldCheck,
  Stethoscope,
  Volume2,
} from "lucide-react";
import { formatShortcutForPlatform, normalizeShortcutForConfig } from "@/lib/shortcut";
import { labelsForLanguage } from "@/lib/labels";
import {
  useConfigQuery,
  useUpdateConfigMutation,
} from "@/lib/queries";
import type { AppConfig, HotkeyConfig } from "@/lib/types";
import { useWorkspaceState } from "@/app/workspace-state";
import { openSystemSettings } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Field, FieldHint, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Checkbox } from "@/components/ui/checkbox";
import { SpeechSettingsFields } from "@/components/speech-settings";
import { ProviderEditor } from "@/components/provider-settings";
import { mergeProviderConfig, sanitizeProviderConfig } from "@/lib/translation-provider";

type QueuedSave = {
  /** Complete settings snapshot awaiting persistence. */
  draft: AppConfig;
  /** User edit generation represented by this snapshot. */
  version: number;
};

const DEFAULT_HOTKEYS: HotkeyConfig = {
  screenshot: "Alt+W",
  selection: "Alt+E",
};

/** Edits settings with serialized persistence and a final save when leaving the page. */
export function SettingsPage() {
  const configQuery = useConfigQuery();
  const updateConfig = useUpdateConfigMutation();
  const workspace = useWorkspaceState();
  const [draft, setDraft] = useState<AppConfig | null>(null);
  const navigate = useNavigate();
  const requestedTab = useRouterState({ select: (state) => state.location.hash });
  const [providerSaveError, setProviderSaveError] = useState("");
  const [savingProvider, setSavingProvider] = useState(false);
  const userEditedRef = useRef(false);
  const saveQueueRef = useRef<Promise<boolean>>(Promise.resolve(true));
  const lastQueuedVersionRef = useRef(0);
  const latestDraftRef = useRef<QueuedSave | null>(null);
  const flushSaveRef = useRef<() => void>(() => {});
  const editVersionRef = useRef(0);
  const speechEnabled = draft?.speech.enabled ?? false;
  const isMacOs = desktopPlatform() === "macos";
  const labels = labelsForLanguage(
    draft?.ui.language ?? configQuery.data?.ui.language,
  );
  // 侧栏快捷入口与页内标签使用同一地址，即使已在设置页也能直接切换。
  const tabs = [
    { value: "interface", icon: MonitorCog, label: labels.settingsInterface },
    { value: "hotkeys", icon: Keyboard, label: labels.settingsHotkeys },
    { value: "provider", icon: ServerCog, label: labels.provider },
    { value: "speech", icon: Volume2, label: labels.speech },
    ...(isMacOs ? [{ value: "diagnostics", icon: Stethoscope, label: labels.diagnostics }] : []),
  ];
  const activeTab = tabs.some((tab) => tab.value === requestedTab) ? requestedTab : "interface";
  latestDraftRef.current = draft ? { draft, version: editVersionRef.current } : null;
  // Keep unmount cleanup current without making it run for every draft change.
  flushSaveRef.current = () => {
    const latest = latestDraftRef.current;
    if (userEditedRef.current && latest) void saveConfig(latest.draft, latest.version);
  };

  useEffect(() => {
    // 服务提交使用乐观缓存，只有原生确认后才允许它进入普通设置草稿。
    if (!configQuery.data || userEditedRef.current || savingProvider) return;
    setDraft(ensureSpeechDefaults(configQuery.data));
  }, [configQuery.data, savingProvider]);

  useEffect(() => {
    if (!draft || !configQuery.data || !userEditedRef.current) return;
    const timeout = window.setTimeout(() => {
      void saveConfig(draft, editVersionRef.current);
    }, 600);
    return () => window.clearTimeout(timeout);
  // A failed optimistic save rolls the cache back; only a new draft should schedule another write.
  }, [draft]);

  /** 切换标签保留草稿，真正离开设置页时才补交防抖中的修改。 */
  useEffect(() => () => flushSaveRef.current(), []);

  if (!draft) {
    return (
      <Card>
        <CardContent role={configQuery.isError ? "alert" : "status"}>
          {configQuery.isError ? (
            <div className="grid gap-3">
              <p>{String(configQuery.error?.message ?? configQuery.error)}</p>
              <Button onClick={() => void configQuery.refetch()}>{labels.refresh}</Button>
            </div>
          ) : labels.loadingSettings}
        </CardContent>
      </Card>
    );
  }

  /** Saves each edit generation once and preserves write order across autosave and dialogs. */
  function saveConfig(nextDraft: AppConfig, version: number): Promise<boolean> {
    if (version <= lastQueuedVersionRef.current) return saveQueueRef.current;
    lastQueuedVersionRef.current = version;
    // The shared mutation scope serializes writes; enqueue now so remounts see this draft.
    const pendingSave = (async () => {
      try {
        const saved = await updateConfig.mutateAsync(sanitizeConfig(nextDraft));
        if (editVersionRef.current === version) {
          userEditedRef.current = false;
          setDraft(ensureSpeechDefaults(saved));
        }
        return true;
      } catch (error) {
        if (editVersionRef.current === version) {
          applyDocumentTheme(configQuery.data?.ui.theme);
          // Leave the failed generation eligible for retry, including an unmount flush.
          lastQueuedVersionRef.current = version - 1;
        }
        const message = error instanceof Error ? error.message : String(error);
        workspace.showError(message);
        return false;
      }
    })();
    saveQueueRef.current = pendingSave;
    return pendingSave;
  }

  /** 上传授权立即保存，失败时恢复原开关，保留尚未提交的其他偏好。 */
  async function changeCloudFallback(checked: boolean) {
    const latest = latestDraftRef.current;
    if (!latest) return;
    const wasEdited = userEditedRef.current;
    const next = structuredClone(latest.draft);
    next.ocr.cloud_fallback = checked;
    const version = ++editVersionRef.current;
    userEditedRef.current = true;
    setDraft(next);
    if (!(await saveConfig(next, version)) && editVersionRef.current === version) {
      userEditedRef.current = wasEdited;
      setDraft(latest.draft);
    }
  }

  /** 先补交普通偏好，服务修改单独排队；失败的服务不会进入防抖或离页保存。 */
  async function saveProviderConfig(nextDraft: AppConfig) {
    const latest = latestDraftRef.current;
    if (!latest || savingProvider) return false;
    setProviderSaveError("");
    setSavingProvider(true);
    try {
      if (userEditedRef.current && !(await saveConfig(latest.draft, latest.version))) return false;
      const merged = mergeProviderConfig(latest.draft, nextDraft);
      const saved = await updateConfig.mutateAsync(sanitizeConfig(merged));
      setDraft(ensureSpeechDefaults(saved));
      return true;
    } catch (error) {
      setProviderSaveError(error instanceof Error ? error.message : String(error));
      return false;
    } finally {
      setSavingProvider(false);
    }
  }

  /** Opens one of the macOS privacy panes and reports unsupported platforms as a normal app error. */
  async function handleOpenSystemSettings(section: "screen_recording" | "accessibility" | "microphone") {
    try {
      await openSystemSettings(section);
    } catch (error) {
      workspace.showError(error instanceof Error ? error.message : String(error));
    }
  }

  return (
    <Tabs.Root className="settings-card" value={activeTab}
      onValueChange={(hash) => void navigate({ to: "/settings", hash, replace: true, resetScroll: false })}>
      <h1 className="sr-only">{labels.settings}</h1>
      <Tabs.List className="settings-tab-list" aria-label={labels.settings}>
        {tabs.map(({ value, icon: Icon, label }) => (
          <Tabs.Trigger className="settings-tab" value={value} key={value} disabled={savingProvider && value !== "provider"}>
            <Icon size={16} aria-hidden="true" />{label}
          </Tabs.Trigger>
        ))}
      </Tabs.List>
      <Tabs.Content className="settings-tab-panel" value="interface">
        <div className="settings-interface-stack">
          <Field>
            <FieldLabel>{labels.theme}</FieldLabel>
            <ThemeChoiceGroup
              value={draft.ui.theme}
              labels={labels}
              onChange={(value) => {
                applyDocumentTheme(value);
                updateDraft(
                  setDraft,
                  userEditedRef,
                  editVersionRef,
                  (next) => (next.ui.theme = value),
                );
              }}
            />
          </Field>
          <Field>
            <FieldLabel>{labels.interfaceLanguage}</FieldLabel>
            <LanguageChoiceGroup
              value={draft.ui.language}
              labels={labels}
              onChange={(value) =>
                updateDraft(
                  setDraft,
                  userEditedRef,
                  editVersionRef,
                  (next) => (next.ui.language = value),
                )
              }
            />
          </Field>
          <label className="settings-switch-row">
            <Switch
              checked={draft.ui.auto_translate}
              onCheckedChange={(checked) =>
                updateDraft(
                  setDraft,
                  userEditedRef,
                  editVersionRef,
                  (next) => (next.ui.auto_translate = checked),
                )
              }
            />
            <span>
              <strong>{labels.autoTranslate}</strong>
              <small className="settings-inline-description">{labels.autoTranslateDescription}</small>
            </span>
          </label>
          {isMacOs && (
            <label className="settings-switch-row">
              <Switch
                aria-label={labels.cloudOcrFallback}
                aria-describedby="cloud-ocr-fallback-description"
                checked={draft.ocr.cloud_fallback ?? false}
                disabled={updateConfig.isPending}
                onCheckedChange={changeCloudFallback}
              />
              <span>
                <strong>{labels.cloudOcrFallback}</strong>
                <small id="cloud-ocr-fallback-description" className="settings-inline-description">
                  {labels.cloudOcrFallbackDescription}
                </small>
              </span>
            </label>
          )}
          <Field>
            <FieldLabel>{labels.resultDock}</FieldLabel>
            <Select
              aria-label={labels.resultDock}
              value={draft.ui.result_panel_dock}
              onChange={(event) =>
                updateDraft(
                  setDraft,
                  userEditedRef,
                  editVersionRef,
                  (next) => (next.ui.result_panel_dock = event.target.value),
                )
              }
            >
              <option value="cursor">{labels.dockCursor}</option>
              <option value="fixed">{labels.dockFixed}</option>
            </Select>
          </Field>
          <Field>
            <FieldLabel>{labels.closeBehavior}</FieldLabel>
            <Select
              aria-label={labels.closeBehavior}
              value={normalizeCloseBehavior(draft.ui.close_behavior)}
              onChange={(event) =>
                updateDraft(
                  setDraft,
                  userEditedRef,
                  editVersionRef,
                  (next) => (next.ui.close_behavior = event.target.value),
                )
              }
            >
              <option value="exit">{labels.closeBehaviorExit}</option>
              <option value="hide">{labels.closeBehaviorHide}</option>
            </Select>
            <FieldHint>{labels.closeBehaviorDescription}</FieldHint>
          </Field>
        </div>
      </Tabs.Content>
      <Tabs.Content className="settings-tab-panel" value="hotkeys">
        <div className="settings-grid">
          <HotkeySettingField
            labels={labels}
            label={labels.screenshotHotkey}
            value={draft.hotkeys.screenshot}
            defaultValue={DEFAULT_HOTKEYS.screenshot}
            onChange={(value) =>
              updateDraft(
                setDraft,
                userEditedRef,
                editVersionRef,
                (next) => (next.hotkeys.screenshot = value),
              )
            }
          />
          <HotkeySettingField
            labels={labels}
            label={labels.selectionHotkey}
            value={draft.hotkeys.selection}
            defaultValue={DEFAULT_HOTKEYS.selection}
            onChange={(value) =>
              updateDraft(
                setDraft,
                userEditedRef,
                editVersionRef,
                (next) => (next.hotkeys.selection = value),
              )
            }
          />
        </div>
      </Tabs.Content>
      <Tabs.Content className="settings-tab-panel settings-provider-page" value="provider" forceMount hidden={activeTab !== "provider"}>
        <ProviderEditor config={draft} error={providerSaveError} labels={labels}
          saving={savingProvider} onSave={saveProviderConfig} onResetError={() => setProviderSaveError("")} />
      </Tabs.Content>
      <Tabs.Content className="settings-tab-panel" value="speech">
        <div className="settings-grid settings-speech-grid">
          <label className="settings-switch-row">
            <Switch
              checked={speechEnabled}
              onCheckedChange={(checked) =>
                updateDraft(
                  setDraft,
                  userEditedRef,
                  editVersionRef,
                  (next) => (next.speech.enabled = checked),
                )
              }
            />
            {labels.speechEnabled}
          </label>
          <SpeechSettingsFields
            config={draft.speech}
            labels={labels}
            onChange={(change) => updateDraft(setDraft, userEditedRef, editVersionRef, (next) => {
              next.speech = { ...next.speech, ...change };
            })}
          />
          {draft.speech.engine !== "local_openai_compatible" && <Field>
            <FieldLabel>{labels.speechAccents}</FieldLabel>
            <div className="settings-checkbox-stack">
              <label className="settings-checkbox-row">
                <Checkbox
                  checked={draft.speech.english_accents.includes("american")}
                  disabled={!speechEnabled}
                  onCheckedChange={(checked) =>
                    updateDraft(
                      setDraft,
                      userEditedRef,
                      editVersionRef,
                      (next) => {
                        next.speech.english_accents = toggleSpeechAccent(
                          next.speech.english_accents,
                          "american",
                          checked === true,
                        );
                        next.speech.english_accent = preferredSpeechAccent(
                          next.speech.english_accents,
                        );
                      },
                    )
                  }
                />
                <span>{labels.englishAccentAmerican}</span>
              </label>
              <label className="settings-checkbox-row">
                <Checkbox
                  checked={draft.speech.english_accents.includes("british")}
                  disabled={!speechEnabled}
                  onCheckedChange={(checked) =>
                    updateDraft(
                      setDraft,
                      userEditedRef,
                      editVersionRef,
                      (next) => {
                        next.speech.english_accents = toggleSpeechAccent(
                          next.speech.english_accents,
                          "british",
                          checked === true,
                        );
                        next.speech.english_accent = preferredSpeechAccent(
                          next.speech.english_accents,
                        );
                      },
                    )
                  }
                />
                <span>{labels.englishAccentBritish}</span>
              </label>
            </div>
          </Field>}
          <SpeechSliderField
            disabled={!speechEnabled}
            label={labels.speechRate}
            max={3}
            min={0.1}
            step={0.1}
            value={draft.speech.rate}
            formatValue={(value) => `${value.toFixed(1)}x`}
            onChange={(value) =>
              updateDraft(
                setDraft,
                userEditedRef,
                editVersionRef,
                (next) => (next.speech.rate = value),
              )
            }
          />
          <SpeechSliderField
            disabled={!speechEnabled}
            label={labels.speechVolume}
            max={1}
            min={0}
            step={0.05}
            value={draft.speech.volume}
            formatValue={(value) => `${Math.round(value * 100)}%`}
            onChange={(value) =>
              updateDraft(
                setDraft,
                userEditedRef,
                editVersionRef,
                (next) => (next.speech.volume = value),
              )
            }
          />
        </div>
      </Tabs.Content>
      {isMacOs && (
        <Tabs.Content className="settings-tab-panel" value="diagnostics">
          <DiagnosticCard
            icon={<ShieldCheck size={17} />}
            label={labels.permissionStatus}
          >
            <PermissionSettingRow
              label={labels.diagnosticsScreenRecording}
              onOpen={() => void handleOpenSystemSettings("screen_recording")}
              openLabel={labels.openSystemSettings}
            />
            <PermissionSettingRow
              label={labels.diagnosticsAccessibility}
              onOpen={() => void handleOpenSystemSettings("accessibility")}
              openLabel={labels.openSystemSettings}
            />
            <PermissionSettingRow
              label={labels.diagnosticsMicrophone}
              onOpen={() => void handleOpenSystemSettings("microphone")}
              openLabel={labels.openSystemSettings}
            />
          </DiagnosticCard>
        </Tabs.Content>
      )}
    </Tabs.Root>
  );
}

/** Presents one diagnostic category with a compact status and supporting details. */
function DiagnosticCard({
  children,
  icon,
  label,
}: {
  /** 可从此处打开的系统设置项。 */
  children: React.ReactNode;
  /** 权限分类图标。 */
  icon: React.ReactNode;
  /** 权限分类标题。 */
  label: string;
}) {
  return (
    <article className="settings-diagnostic-card">
      <div className="settings-diagnostic-card-heading">
        <span className="settings-diagnostic-icon" aria-hidden="true">{icon}</span>
        <strong>{label}</strong>
      </div>
      <div className="settings-diagnostic-details">{children}</div>
    </article>
  );
}

/** Renders a permission label together with the system-settings shortcut for that permission. */
function PermissionSettingRow({
  label,
  onOpen,
  openLabel,
}: {
  /** 系统权限名称。 */
  label: string;
  /** 请求打开对应的系统偏好设置。 */
  onOpen: () => void;
  /** 跳转按钮的本地化文案。 */
  openLabel: string;
}) {
  return (
    <div className="settings-permission-row">
      <span>{label}</span>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        aria-label={`${openLabel}: ${label}`}
        onClick={onOpen}
      >
        <ExternalLink size={14} />
        {openLabel}
      </Button>
    </div>
  );
}

/** 快捷键和独立的恢复默认操作共享一行。 */
function HotkeySettingField({
  defaultValue,
  label,
  labels,
  onChange,
  value,
}: {
  /** 恢复时使用的出厂组合键。 */
  defaultValue: string;
  /** 按键绑定的操作名称。 */
  label: string;
  /** 当前界面语言的文案。 */
  labels: ReturnType<typeof labelsForLanguage>;
  /** 写入尚未保存的按键组合。 */
  onChange: (value: string) => void;
  /** 当前绑定的原生组合键。 */
  value: string;
}) {
  const normalizedValue = normalizeShortcutForConfig(value);
  const normalizedDefaultValue = normalizeShortcutForConfig(defaultValue);

  return (
    <div className="settings-hotkey-field">
      <FieldLabel>{label}</FieldLabel>
      <div className="settings-hotkey-row">
        <HotkeyInput
          label={label}
          labels={labels}
          value={value}
          onChange={onChange}
        />
        <Button
          type="button"
          variant="secondary"
          disabled={normalizedValue === normalizedDefaultValue}
          onClick={() => onChange(defaultValue)}
        >
          {labels.resetHotkey}
        </Button>
      </div>
    </div>
  );
}

/** Presents a labeled speech slider with an accessible name and formatted value. */
function SpeechSliderField({
  disabled,
  formatValue,
  label,
  max,
  min,
  onChange,
  step,
  value,
}: {
  /** Whether the slider is unavailable. */
  disabled?: boolean;
  /** Formats the current numeric value for display. */
  formatValue: (value: number) => string;
  /** Visible label and accessible slider name. */
  label: string;
  /** Maximum permitted value. */
  max: number;
  /** Minimum permitted value. */
  min: number;
  /** Receives the numeric selection. */
  onChange: (value: number) => void;
  /** Distance between selectable values. */
  step: number;
  /** Current numeric selection. */
  value: number;
}) {
  return (
    <Field>
      <div className="settings-slider-label-row">
        <FieldLabel>{label}</FieldLabel>
        <span className="settings-slider-value">{formatValue(value)}</span>
      </div>
      <Input
        aria-label={label}
        disabled={disabled}
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        onChange={(event) => onChange(Number(event.target.value))}
      />
    </Field>
  );
}

/** Selects the application display language using a labeled native control. */
function LanguageChoiceGroup({
  labels,
  onChange,
  value,
}: {
  /** Localized language labels. */
  labels: ReturnType<typeof labelsForLanguage>;
  /** Applies the chosen application language. */
  onChange: (value: string) => void;
  /** Current application language code. */
  value: string;
}) {
  return (
    <Select aria-label={labels.interfaceLanguage} value={value} onChange={(event) => onChange(event.target.value)}>
      <option value="zh_cn">{labels.languageChinese}</option>
      <option value="en">{labels.languageEnglish}</option>
    </Select>
  );
}

/** Renders the mutually exclusive system, light, and dark appearance choices. */
function ThemeChoiceGroup({
  labels,
  onChange,
  value,
}: {
  /** Localized theme labels. */
  labels: ReturnType<typeof labelsForLanguage>;
  /** Applies the chosen appearance. */
  onChange: (value: string) => void;
  /** Current system, light, or dark theme. */
  value: string;
}) {
  return (
    <div className="settings-theme-options" role="radiogroup" aria-label={labels.theme}>
      <div className="settings-choice-grid">
        <SettingsChoiceCard
          checked={value === "system"}
          label={labels.themeSystem}
          preview={<ThemePreview tone="system" />}
          onClick={() => onChange("system")}
        />
        <SettingsChoiceCard
          checked={value === "light"}
          label={labels.themeLight}
          preview={<ThemePreview tone="light" />}
          onClick={() => onChange("light")}
        />
        <SettingsChoiceCard
          checked={value === "dark"}
          label={labels.themeDark}
          preview={<ThemePreview tone="dark" />}
          onClick={() => onChange("dark")}
        />
      </div>
    </div>
  );
}

/** Draws a compact visual sample for a system, light, or dark theme. */
function ThemePreview({ tone }: {
  /** Appearance represented by the miniature preview. */
  tone: "system" | "light" | "dark";
}) {
  return (
    <span className={`settings-theme-preview settings-theme-preview-${tone}`}>
      <span />
      <span />
      <span />
    </span>
  );
}

/** Renders one accessible radio-style theme choice card. */
function SettingsChoiceCard({
  checked,
  label,
  onClick,
  preview,
}: {
  /** Whether the appearance is selected. */
  checked: boolean;
  /** Accessible choice name. */
  label: string;
  /** Selects this appearance. */
  onClick: () => void;
  /** Miniature appearance preview. */
  preview: React.ReactNode;
}) {
  return (
    <button
      className={checked ? "settings-choice-card is-selected" : "settings-choice-card"}
      type="button"
      role="radio"
      aria-checked={checked}
      onClick={onClick}
    >
      <span className="settings-choice-preview" aria-hidden="true">
        {preview}
      </span>
      <span className="settings-choice-footer">
        <span className="settings-choice-radio" aria-hidden="true" />
        <span>{label}</span>
      </span>
    </button>
  );
}

/** 捕获组合键，保留 Tab 在各设置项间的焦点导航。 */
function HotkeyInput({
  label,
  labels,
  value,
  onChange,
}: {
  /** 输入框对应的快捷操作名称。 */
  label: string;
  /** 录入提示使用的本地化文案。 */
  labels: ReturnType<typeof labelsForLanguage>;
  /** 当前配置中的按键值。 */
  value: string;
  /** 接收规范化后的按键组合。 */
  onChange: (value: string) => void;
}) {
  const shortcutPlatform = useMemo(desktopPlatform, []);

  return (
    <Input
      aria-label={label}
      value={formatShortcutForPlatform(value, shortcutPlatform).split("+").join(" + ")}
      onChange={(event) =>
        onChange(normalizeShortcutForConfig(event.target.value))
      }
      onKeyDown={(event) => {
        if (event.key === "Tab" && !event.ctrlKey && !event.altKey && !event.metaKey) return;
        event.preventDefault();
        const shortcut = shortcutFromKeyboardEvent(event, shortcutPlatform);
        if (shortcut) onChange(shortcut);
      }}
      placeholder={labels.hotkeyInputPlaceholder}
    />
  );
}

function shortcutFromKeyboardEvent(
  event: React.KeyboardEvent<HTMLInputElement>,
  platform: DesktopPlatform,
) {
  const key = normalizeShortcutKey(event.key, event.code);
  const modifiers = shortcutModifiersFromKeyboardEvent(event, platform);

  if (!key || isShortcutModifierKey(key)) {
    return "";
  }
  return [...modifiers, key].join("+");
}

function shortcutModifiersFromKeyboardEvent(
  event: React.KeyboardEvent<HTMLInputElement>,
  platform: DesktopPlatform,
) {
  const modifiers = [];
  if (event.metaKey) modifiers.push(platform === "macos" ? "Cmd" : "Super");
  if (event.ctrlKey) modifiers.push("Ctrl");
  if (event.altKey) modifiers.push("Alt");
  if (event.shiftKey) modifiers.push("Shift");
  return modifiers;
}

function normalizeShortcutKey(key: string, code: string) {
  const physicalKey = normalizeShortcutCode(code);
  if (physicalKey) return physicalKey;
  if (!key || key === "Dead" || key === "Process" || key === "Unidentified") {
    return "";
  }
  if (key === " ") return "Space";
  if (key.length === 1) return key.toUpperCase();
  return key;
}

function normalizeShortcutCode(code: string) {
  if (code.startsWith("Key")) return code.slice(3).toUpperCase();
  if (code.startsWith("Digit")) return code.slice(5);
  if (code.startsWith("Numpad")) return code.slice(6);
  if (/^F\d{1,2}$/.test(code)) return code;
  const specialKeys: Record<string, string> = {
    ArrowDown: "Down",
    ArrowLeft: "Left",
    ArrowRight: "Right",
    ArrowUp: "Up",
    Backquote: "`",
    Backspace: "Backspace",
    Backslash: "\\",
    BracketLeft: "[",
    BracketRight: "]",
    Comma: ",",
    Delete: "Delete",
    End: "End",
    Equal: "=",
    Enter: "Enter",
    Escape: "Escape",
    Home: "Home",
    Insert: "Insert",
    Minus: "-",
    PageDown: "PageDown",
    PageUp: "PageUp",
    Period: ".",
    Quote: "'",
    Semicolon: ";",
    Slash: "/",
    Space: "Space",
    Tab: "Tab",
  };
  return specialKeys[code] ?? "";
}

function isShortcutModifierKey(key: string) {
  return ["Alt", "Control", "Meta", "OS", "Shift", "Super"].includes(key);
}

function applyDocumentTheme(theme?: string) {
  document.documentElement.dataset.theme = theme?.trim() || "system";
}

function updateDraft(
  setDraft: React.Dispatch<React.SetStateAction<AppConfig | null>>,
  userEditedRef: React.MutableRefObject<boolean>,
  editVersionRef: React.MutableRefObject<number>,
  updater: (draft: AppConfig) => void,
) {
  userEditedRef.current = true;
  editVersionRef.current += 1;
  setDraft((current) => {
    if (!current) return current;
    const next = structuredClone(current);
    updater(next);
    return next;
  });
}

/** Normalizes editable values without replacing independent speech preferences. */
function sanitizeConfig(config: AppConfig): AppConfig {
  const next = sanitizeProviderConfig(ensureSpeechDefaults(config));
  next.target_lang = next.target_lang.trim();
  next.ui.theme = next.ui.theme.trim();
  next.ui.language = next.ui.language.trim();
  next.ui.close_behavior = normalizeCloseBehavior(next.ui.close_behavior);
  next.hotkeys.screenshot = normalizeShortcutForConfig(next.hotkeys.screenshot);
  next.hotkeys.selection = normalizeShortcutForConfig(next.hotkeys.selection);
  next.translator.openai_compatible.base_url =
    next.translator.openai_compatible.base_url.trim();
  next.translator.openai_compatible.api_key = optionalTrim(
    next.translator.openai_compatible.api_key,
  );
  next.translator.openai_compatible.model =
    next.translator.openai_compatible.model.trim();
  next.translator.local_http.endpoint =
    next.translator.local_http.endpoint.trim();
  next.speech.english_accents = normalizeSpeechAccents(next.speech.english_accents);
  // The preferred accent is independent of the optional buttons shown in the workspace.
  if (next.speech.english_accent !== "american" && next.speech.english_accent !== "british") {
    next.speech.english_accent = preferredSpeechAccent(next.speech.english_accents);
  }
  next.speech.rate = clampNumber(next.speech.rate, 0.1, 3);
  next.speech.volume = clampNumber(next.speech.volume, 0, 1);
  return next;
}

/** Keeps the close policy within the values understood by the native window handler. */
function normalizeCloseBehavior(value: string | undefined) {
  return value === "exit" ? "exit" : "hide";
}

function optionalTrim(value: string | null | undefined) {
  const trimmed = value?.trim() ?? "";
  return trimmed ? trimmed : null;
}

/** Fills missing speech fields while preserving a valid saved default accent. */
function ensureSpeechDefaults(config: AppConfig): AppConfig {
  const next = structuredClone(config);
  next.speech = {
    ...defaultSpeechConfig(),
    ...(next.speech ?? {}),
  };
  next.speech.english_accents = normalizeSpeechAccents(next.speech.english_accents);
  // The preferred accent is independent of the optional buttons shown in the workspace.
  if (next.speech.english_accent !== "american" && next.speech.english_accent !== "british") {
    next.speech.english_accent = preferredSpeechAccent(next.speech.english_accents);
  }
  return next;
}

/** 为旧版配置补齐系统默认来源与中英文音色。 */
function defaultSpeechConfig(): AppConfig["speech"] {
  return {
    enabled: true,
    engine: "system",
    cloud_voice_by_lang: { zh_cn: "冰糖", en: "Mia" },
    local_ai: { endpoint: "", api_key: null, model: "", voice: "", response_format: "wav" },
    english_accent: "american",
    english_accents: ["american", "british"],
    rate: 1,
    volume: 1,
  };
}

function toggleSpeechAccent(accents: string[], accent: string, enabled: boolean) {
  const current = normalizeSpeechAccents(accents);
  if (!enabled) return current.filter((value) => value !== accent);
  return normalizeSpeechAccents([...current, accent]);
}

function preferredSpeechAccent(accents: string[]) {
  return accents.includes("british") && !accents.includes("american")
    ? "british"
    : "american";
}

function normalizeSpeechAccents(accents: string[] | undefined) {
  const normalized: string[] = [];
  for (const accent of accents ?? []) {
    if ((accent === "american" || accent === "british") && !normalized.includes(accent)) {
      normalized.push(accent);
    }
  }
  return normalized;
}

function clampNumber(value: number, min: number, max: number) {
  if (!Number.isFinite(value)) return min;
  return Math.min(Math.max(value, min), max);
}
