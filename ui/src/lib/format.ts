import type { Labels } from "@/lib/labels";
import type { HistoryRecord } from "@/lib/types";
import { languageDisplayName } from "@/lib/language";

export function singleLineText(value: string) {
  return value.split(/\s+/).filter(Boolean).join(" ");
}

export function formatHistoryForClipboard(items: HistoryRecord[]) {
  return items
    .map((item) => `[${item.source}] ${singleLineText(item.source_text)} -> ${singleLineText(item.translated_text)}`)
    .join("\n");
}

export function sourceLabel(source: string, labels: Labels) {
  switch (source.trim()) {
    case "":
      return labels.noResult;
    case "text":
      return labels.sourceTextKind;
    case "screenshot":
      return labels.sourceScreenshot;
    case "selection":
      return labels.sourceSelection;
    case "image":
      return labels.sourceImage;
    default:
      return source;
  }
}

/** 固钉窗口和历史记录按界面语言展示目标语种，保留自动识别提示。 */
export function targetLangLabel(targetLang: string, labels: Labels, uiLanguage?: string) {
  const value = targetLang.trim();
  if (!value) return labels.noTarget;
  if (value === "auto") return labels.autoDetectLanguage;
  return languageDisplayName(value, uiLanguage);
}

export function resultMetadataLabel(source: string, targetLang: string, labels: Labels) {
  const sourceValue = sourceLabel(source, labels);
  const targetValue = targetLangLabel(targetLang, labels);
  if (sourceValue === labels.noResult && targetValue === labels.noTarget) return labels.noResult;
  if (targetValue === labels.noTarget) return sourceValue;
  if (sourceValue === labels.noResult) return targetValue;
  return `${sourceValue} -> ${targetValue}`;
}

export function historyItemMeta(item: HistoryRecord, labels: Labels) {
  const source = sourceLabel(item.source, labels);
  return item.target_lang.trim() ? `${source} -> ${languageDisplayName(item.target_lang)}` : source;
}

/** 返回服务的本地化名称，兼容历史配置中的标识。 */
export function translatorProviderLabel(provider: string | undefined, labels: Labels): string {
  switch (provider?.trim()) {
    case "deepl":
      return "DeepL";
    case "google":
      return labels.googleApiProvider;
    case "google_web":
    case "google-web":
      return labels.googleWebProvider;
    case "index_translate":
      return labels.indexTranslateProvider;
    case "snaptext_cloud":
    case "openai_compatible":
    case "local_http":
    case undefined:
    case "":
      return labels.snaptextCloudProvider;
    default:
      return provider ?? labels.snaptextCloudProvider;
  }
}

export function translatorProviderDetailLabel(
  provider: string | undefined,
  _endpoint: string | undefined,
  labels: Labels,
) {
  if (provider?.trim() !== "snaptext_cloud") {
    return translatorProviderLabel(provider, labels);
  }
  return labels.snaptextCloudProvider;
}
