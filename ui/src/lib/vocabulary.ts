import { AUTO_SOURCE_LANG, detectSourceLang, normalizeLangCode } from "@/lib/language";
import type { DictionaryEntry, VocabularyDraft } from "@/lib/types";

/** 仅返回可以直接保存的具体语言，未知语言在收录时由用户确认。 */
export function specificLanguage(value?: string) {
  const language = normalizeLangCode(value ?? "");
  return [AUTO_SOURCE_LANG, "und"].includes(language.toLowerCase()) ? "" : language;
}

/** 对原文选词优先使用明确的来源语言，短词可借用完整段落的语言线索。 */
export function selectedLanguage(selection: string, context: string, sourceLang: string) {
  const explicit = specificLanguage(sourceLang);
  if (explicit) return explicit;
  const detected = specificLanguage(detectSourceLang(selection));
  const surrounding = specificLanguage(detectSourceLang(context));
  // 汉字在中日韩共用，语境包含假名或韩文字母时优先采用整句判断。
  if (detected === "zh_cn" && (surrounding === "ja" || surrounding === "ko")) return surrounding;
  if (detected) return detected;
  // 拉丁短词独立于周围的非拉丁文字，避免将中文段落中的英文缩写直接收录为中文。
  if (/\p{Script=Latin}/u.test(selection) && ["en", "fr", "de", "es", "it", "pt", "nl"].includes(surrounding)) {
    return surrounding;
  }
  return "";
}

/** 仅用于在当前词典中归组匹配，持久化时由 Rust 再次独立归一化。 */
function normalizedHeadword(text: string) {
  return text.normalize("NFKC").trim().replace(/\s+/gu, " ").toLowerCase();
}

/** 从实际词头判断归属，包括中译英时词典返回的英文词头。 */
export function dictionaryLanguage(headword: string, source: string, sourceLang: string, translation: string, targetLang: string) {
  const word = normalizedHeadword(headword);
  const original = normalizedHeadword(source);
  const translated = normalizedHeadword(translation);
  if (word === original) return selectedLanguage(headword, source, sourceLang);
  if (word === translated) return selectedLanguage(headword, translation, targetLang);

  /** 按词界匹配拉丁单词，按上下文识别无空格的汉字词组。 */
  function containsWord(text: string) {
    return /\p{Script=Han}/u.test(word)
      ? text.includes(word)
      : (" " + text.replace(/[\p{P}\s]+/gu, " ") + " ").includes(" " + word + " ");
  }
  if (containsWord(original)) return selectedLanguage(headword, source, sourceLang);
  if (containsWord(translated)) return selectedLanguage(headword, translation, targetLang);
  return specificLanguage(detectSourceLang(headword));
}

/** 选中词头时预填所有相同拼写的词性和来源。 */
export function wordDraft(word = "", language = "", entries: DictionaryEntry[] = []): VocabularyDraft {
  const key = normalizedHeadword(word);
  return {
    word: word.trim(),
    language: specificLanguage(language),
    dictionary_entries: entries.filter((entry) => normalizedHeadword(entry.headword) === key),
    definition: "",
    notes: "",
  };
}

/** 展示释义与翻译的并集，保留原始顺序。 */
export function meanings(entry: DictionaryEntry) {
  return [...new Set([...(entry.definitions ?? []), ...(entry.translations ?? [])].map((item) => item.trim()).filter(Boolean))];
}
