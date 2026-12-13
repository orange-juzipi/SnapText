import { useState } from "react";
import { Check, Eye, EyeOff, Languages } from "lucide-react";
import { labelsForLanguage } from "@/lib/labels";
import { translatorProviderLabel } from "@/lib/format";
import { PROVIDER_IDS, providerRequiresApiKey, visibleProvider, type ProviderId } from "@/lib/translation-provider";
import type { AppConfig } from "@/lib/types";
import deeplProviderIcon from "@/assets/provider-icons/deepl.svg";
import googleTranslateProviderIcon from "@/assets/provider-icons/google-translate.ico";
import snaptextProviderIcon from "@/assets/provider-icons/snaptext.svg";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Field, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";

type ProviderInputPath =
  | "deepl_base_url"
  | "deepl_api_key"
  | "google_base_url"
  | "google_api_key";

type ProviderEditorProps = {
  /** 当前配置，未编辑时实时跟随外部更新。 */
  config: AppConfig;
  /** Persistence failure displayed alongside the provider fields. */
  error: string;
  /** Localized dialog labels. */
  labels: ReturnType<typeof labelsForLanguage>;
  /** 页内保存返回成功标记，工作台弹窗自行处理关闭。 */
  onSave: (config: AppConfig) => Promise<boolean | void>;
  /** Prevents edits while a save is pending. */
  saving: boolean;
};

/** 工作台弹窗复用设置页编辑器，关闭时卸载独立草稿。 */
export function ProviderDialog({ open, onOpenChange, ...editor }: ProviderEditorProps & {
  /** 工作台是否正在配置翻译服务。 */
  open: boolean;
  /** 通知工作台打开或关闭弹窗。 */
  onOpenChange: (open: boolean) => void;
}) {
  return (
    <Dialog open={open} onOpenChange={(nextOpen) => { if (!editor.saving) onOpenChange(nextOpen); }}>
      <DialogContent className="settings-provider-dialog" aria-describedby={undefined}>
        <DialogHeader>
          <DialogTitle>{editor.labels.providerDialogTitle}</DialogTitle>
        </DialogHeader>
        <ProviderEditor {...editor} onCancel={() => onOpenChange(false)} />
      </DialogContent>
    </Dialog>
  );
}

/** 独立保留未启用的服务配置，普通偏好的自动保存不会提交这里的更改。 */
export function ProviderEditor({ config, error, labels, onCancel, onResetError, onSave, saving }: ProviderEditorProps & {
  /** 弹窗取消时关闭，页内取消时只还原已保存的配置。 */
  onCancel?: () => void;
  /** 取消或修改未保存的草稿时清除上一次失败提示。 */
  onResetError?: () => void;
}) {
  const [draft, setDraft] = useState<AppConfig | null>(null);
  const localConfig = draft ?? config;
  const [showApiKey, setShowApiKey] = useState(false);
  const selectedProvider = visibleProvider(localConfig.translator.provider);
  const selectedMeta = providerMeta(selectedProvider, labels);
  const requiresApiKey = providerRequiresApiKey(selectedProvider);
  const isDirectProvider = selectedProvider === "google_web" || selectedProvider === "index_translate";
  const apiKey = selectedProvider === "deepl"
    ? localConfig.translator.deepl.api_key ?? ""
    : selectedProvider === "google"
      ? localConfig.translator.google.api_key ?? ""
      : "";
  const canSave = !saving && Boolean(onCancel || draft) && (!requiresApiKey || apiKey.trim().length > 0);

  /** 清除暂存配置，并让敏感输入恢复遮盖状态。 */
  function resetDraft() {
    onResetError?.();
    setDraft(null);
    setShowApiKey(false);
  }

  /** 仅在原生写入成功后恢复对已保存配置的跟随。 */
  async function submitDraft() {
    if (await onSave(localConfig)) resetDraft();
  }

  /** Updates an isolated provider draft without touching the cached settings. */
  function updateLocal(updater: (next: AppConfig) => void) {
    if (error) onResetError?.();
    setDraft((current) => {
      const next = structuredClone(current ?? config);
      updater(next);
      return next;
    });
  }

  /** Selects the active provider and synchronizes the official service flag. */
  function selectProvider(provider: ProviderId) {
    if (provider === selectedProvider) return;
    setShowApiKey(false);
    updateLocal((next) => {
      next.translator.provider = provider;
      next.translator.snaptext_cloud.enabled = provider === "snaptext_cloud";
    });
  }

  /** Writes the selected provider field into the dialog draft. */
  function setProviderInput(path: ProviderInputPath, value: string) {
    updateLocal((next) => setProviderValue(next, path, value));
  }

  return (
    <>
      <div className="settings-provider-dialog-body">
        <div className="settings-provider-list" role="radiogroup" aria-label={labels.provider}>
          {PROVIDER_IDS.map((provider) => {
            const meta = providerMeta(provider, labels);
            const selected = provider === selectedProvider;
            return (
              <button
                key={provider}
                type="button"
                className={selected ? "settings-provider-card is-selected" : "settings-provider-card"}
                role="radio"
                aria-checked={selected}
                disabled={saving}
                onClick={() => selectProvider(provider)}
              >
                <ProviderLogo provider={provider} icon={meta.icon} />
                <span className="settings-provider-card-copy">
                  <strong>{meta.name}</strong>
                </span>
                {selected ? <Check size={16} aria-hidden="true" /> : null}
              </button>
            );
          })}
        </div>

        <div className="settings-provider-config-panel">
          <div className="settings-provider-config-heading">
            <ProviderLogo provider={selectedProvider} icon={selectedMeta.icon} />
            <div>
              <h3>{selectedMeta.name}</h3>
              {!isDirectProvider ? <p>{selectedMeta.description}</p> : null}
            </div>
          </div>

          {isDirectProvider ? (
            <div className="settings-provider-empty-config">
              <strong>{labels.noApiKeyRequired}</strong>
              <span>{selectedMeta.description}</span>
            </div>
          ) : selectedProvider === "snaptext_cloud" ? (
            <div className="settings-provider-form">
              <label className="settings-provider-privacy-toggle">
                <input
                  type="checkbox"
                  disabled={saving}
                  checked={localConfig.translator.snaptext_cloud.privacy_sensitive}
                  onChange={(event) =>
                    updateLocal((next) => {
                      next.translator.snaptext_cloud.privacy_sensitive = event.target.checked;
                    })
                  }
                />
                <span>{labels.snaptextCloudPrivacyMode}</span>
              </label>
            </div>
          ) : (
            <div className="settings-provider-form">
              <Field>
                <FieldLabel>{selectedMeta.name} Base URL</FieldLabel>
                <Input
                  disabled={saving}
                  aria-label={`${selectedMeta.name} Base URL`}
                  value={
                    selectedProvider === "deepl"
                      ? localConfig.translator.deepl.base_url
                      : localConfig.translator.google.base_url
                  }
                  onChange={(event) =>
                    setProviderInput(
                      selectedProvider === "deepl" ? "deepl_base_url" : "google_base_url",
                      event.target.value,
                    )
                  }
                />
              </Field>

              <Field>
                <FieldLabel>{selectedMeta.name} API Key</FieldLabel>
                <div className="settings-secret-input-row">
                  <Input
                    disabled={saving}
                    aria-label={`${selectedMeta.name} API Key`}
                    value={apiKey}
                    type={showApiKey ? "text" : "password"}
                    placeholder={labels.providerApiKeyPlaceholder}
                    onChange={(event) =>
                      setProviderInput(
                        selectedProvider === "deepl" ? "deepl_api_key" : "google_api_key",
                        event.target.value,
                      )
                    }
                  />
                  <Button
                    type="button"
                    size="icon"
                    variant="ghost"
                    aria-label={showApiKey ? labels.hideApiKey : labels.showApiKey}
                    disabled={saving}
                    onClick={() => setShowApiKey((current) => !current)}
                  >
                    {showApiKey ? <EyeOff size={16} /> : <Eye size={16} />}
                  </Button>
                </div>
              </Field>
            </div>
          )}

          {requiresApiKey && !apiKey.trim() ? (
            <p className="settings-provider-error">{labels.providerApiKeyRequired}</p>
          ) : null}
          {error ? <p role="alert" className="settings-provider-error">{error}</p> : null}
        </div>
      </div>

      <DialogFooter className="provider-editor-footer">
        {!onCancel && <span className="provider-current">{labels.currentProvider} · {translatorProviderLabel(config.translator.provider, labels)}</span>}
        <Button type="button" variant="ghost" disabled={saving || (!onCancel && !draft)} onClick={onCancel ?? resetDraft}>
          {labels.cancel}
        </Button>
        <Button
          type="button"
          variant="primary"
          disabled={!canSave}
          onClick={submitDraft}
        >
          {saving ? labels.saving : labels.saveAndEnableProvider}
        </Button>
      </DialogFooter>
    </>
  );
}

/** 统一显示品牌图标，未提供品牌资源的服务使用翻译图标。 */
function ProviderLogo({ provider, icon }: {
  /** 用于选择对应的图标样式。 */
  provider: ProviderId;
  /** 可选的本地品牌资源地址。 */
  icon?: string;
}) {
  return (
    <span className={`settings-provider-logo settings-provider-logo-${provider}`} aria-hidden="true">
      {icon ? <img src={icon} alt="" /> : <Languages size={20} />}
    </span>
  );
}

type ProviderMetadata = {
  /** 服务对应的可选本地品牌图标。 */
  icon?: string;
  /** 区分官方 API 与网页直连的本地化服务名称。 */
  name: string;
  /** 当前服务的密钥要求、连接方式和使用限制。 */
  description: string;
};

/** 将服务标识转换为统一名称、说明与品牌图标。 */
function providerMeta(provider: ProviderId, labels: ReturnType<typeof labelsForLanguage>): ProviderMetadata {
  const name = translatorProviderLabel(provider, labels);
  switch (provider) {
    case "snaptext_cloud":
      return { icon: snaptextProviderIcon, name, description: labels.snaptextCloudDescription };
    case "deepl":
      return { icon: deeplProviderIcon, name, description: labels.deeplProviderDescription };
    case "google":
      return { icon: googleTranslateProviderIcon, name, description: labels.googleProviderDescription };
    case "google_web":
      return { icon: googleTranslateProviderIcon, name, description: labels.googleWebProviderDescription };
    case "index_translate":
      return { name, description: labels.indexTranslateProviderDescription };
  }
}

/** 将凭据或地址写入对应的官方 API 配置，网页直连不接收这些输入。 */
function setProviderValue(
  config: AppConfig,
  path: ProviderInputPath,
  value: string,
) {
  switch (path) {
    case "deepl_base_url":
      config.translator.deepl.base_url = value;
      break;
    case "deepl_api_key":
      config.translator.deepl.api_key = value;
      break;
    case "google_base_url":
      config.translator.google.base_url = value;
      break;
    case "google_api_key":
      config.translator.google.api_key = value;
      break;
  }
}
