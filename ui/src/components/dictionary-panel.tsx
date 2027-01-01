import { useQuery } from "@tanstack/react-query";
import { Volume2 } from "lucide-react";
import { useMemo, useState } from "react";
import { AddWordButton } from "@/components/vocabulary-editor";
import { getVocabularyStates } from "@/lib/api";
import { useConfigQuery } from "@/lib/queries";
import { dictionaryLanguage, meanings, wordDraft } from "@/lib/vocabulary";
import type { DictionaryEntry, VocabularyDraft } from "@/lib/types";
import type { Labels } from "@/lib/labels";

type DictionaryPanelProps = {
  /** 当前翻译的词典条目。 */
  entries?: DictionaryEntry[];
  /** 当前界面语言。 */
  labels: Labels;
  /** 固钉窗口采用紧凑排版。 */
  compact?: boolean;
  /** 朗读中的词头。 */
  activeSpeechKey?: string | null;
  /** 词条发音优先使用实际词头语言。 */
  onSpeakEntry?: (entry: DictionaryEntry, key: string, language: string) => void;
  /** 翻译时提交的原文。 */
  source: string;
  /** 已确认的原文语言。 */
  sourceLang?: string;
  /** 译文供判断词头究竟来自哪一栏。 */
  translation: string;
  /** 翻译后得到的具体目标语言。 */
  targetLang: string;
};

type NormalizedDictionaryEntry = Omit<DictionaryEntry, "translations" | "definitions"> & {
  /** 已去除空白项的翻译。 */
  translations: string[];
  /** 已去除空白项的定义。 */
  definitions: string[];
};

/** 批量读取可见词头的生词状态，主窗口和独立窗口共用。 */
export function DictionaryPanel({
  entries, labels, compact = false, activeSpeechKey, onSpeakEntry, source,
  sourceLang = "", translation, targetLang,
}: DictionaryPanelProps) {
  const [expanded, setExpanded] = useState(false);
  const normalizedEntries = useMemo(() => normalizeDictionaryEntries(entries), [entries]);
  const visibleLimit = 2;
  const visibleEntries = expanded ? normalizedEntries : normalizedEntries.slice(0, visibleLimit);
  const firstEntry = normalizedEntries[0];
  const hasHiddenEntries = normalizedEntries.length > visibleLimit;

  const keys = visibleEntries.map(({ headword }) => ({
    word: headword,
    language: dictionaryLanguage(headword, source, sourceLang, translation, targetLang) || undefined,
  }));
  const states = useQuery({
    queryKey: ["vocabulary", "states", keys],
    queryFn: () => getVocabularyStates(keys),
    enabled: keys.length > 0,
    gcTime: 0,
  });

  // 词典数据缺失时不渲染，保持旧翻译结果页面的紧凑布局。
  if (!normalizedEntries.length) return null;

  return (
    <section
      className={[
        "dictionary-panel",
        compact ? "dictionary-panel-compact" : "",
        expanded ? "dictionary-panel-expanded" : "",
      ].filter(Boolean).join(" ")}
    >
      <div className="dictionary-panel-header">
        <div className="dictionary-panel-title-wrap">
          <span className="dictionary-panel-title">{labels.dictionary}</span>
          {firstEntry.phonetic ? (
            <span className="dictionary-panel-query">
              {firstEntry.headword} / {firstEntry.phonetic} /
            </span>
          ) : (
            <span className="dictionary-panel-query">{firstEntry.headword}</span>
          )}
        </div>
        {hasHiddenEntries ? (
          <button
            type="button"
            className="dictionary-panel-toggle"
            aria-expanded={expanded}
            onClick={() => setExpanded((current) => !current)}
          >
            {expanded ? labels.collapse : `${labels.viewAll} ${normalizedEntries.length}`}
          </button>
        ) : null}
      </div>
      <div className="dictionary-entry-list">
        {visibleEntries.map((entry, index) => (
          <DictionaryEntryRow
            entry={entry}
            draft={wordDraft(entry.headword, keys[index].language, normalizedEntries)}
            added={states.data?.[index]}
            activeSpeechKey={activeSpeechKey}
            key={`${entry.source}:${entry.headword}:${entry.part_of_speech}:${index}`}
            labels={labels}
            onSpeakEntry={onSpeakEntry}
          />
        ))}
      </div>
    </section>
  );
}

/** 展开释义，保留发音和一次收录同词多个词性的入口。 */
function DictionaryEntryRow({
  activeSpeechKey, entry, labels, onSpeakEntry, draft, added,
}: {
  /** 当前朗读标记。 */
  activeSpeechKey?: string | null;
  /** 已清理的词典条目。 */
  entry: NormalizedDictionaryEntry;
  /** 界面文案。 */
  labels: Labels;
  /** 播放词条发音。 */
  onSpeakEntry?: DictionaryPanelProps["onSpeakEntry"];
  /** 包含其他相同词头释义的收录草稿。 */
  draft: VocabularyDraft;
  /** 是否已收录。 */
  added?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const allMeanings = meanings(entry);
  const definitions = allMeanings.slice(0, open ? undefined : 12);
  const hasMoreDefinitions = allMeanings.length > definitions.length;
  const english = useConfigQuery().data?.ui.language === "en";
  const speechKey = `dictionary:${entry.source}:${entry.headword}`;
  const isSpeaking = activeSpeechKey === speechKey;

  return (
    <article className={open ? "dictionary-entry dictionary-entry-open" : "dictionary-entry"}>
      <div className="dictionary-entry-topline">
        <button
          type="button"
          className="dictionary-entry-word-button"
          onClick={() => setOpen((current) => !current)}
          aria-expanded={open}
        >
          <span className="dictionary-entry-word">{entry.headword}</span>
        </button>
        {entry.phonetic ? <span className="dictionary-entry-phonetic">/{entry.phonetic}/</span> : null}
        {onSpeakEntry ? (
          <button
            type="button"
            className={isSpeaking ? "dictionary-entry-speak dictionary-entry-speak-active" : "dictionary-entry-speak"}
            onClick={() => onSpeakEntry(entry, speechKey, draft.language)}
            aria-label={`${entry.headword} ${labels.playTranslation}`}
          >
            <Volume2 size={15} />
          </button>
        ) : null}
        <AddWordButton draft={draft} label={labels.addVocabulary} added={added} />
      </div>
      <button
        type="button"
        className="dictionary-entry-definition"
        onClick={() => setOpen((current) => !current)}
        aria-expanded={open}
      >
        {entry.part_of_speech && <span className="dictionary-entry-pos">{english ? entry.part_of_speech : partOfSpeechLabel(entry.part_of_speech)}</span>}
        <span className="dictionary-entry-meanings">
          {definitions.map((definition) => (
            <span className="dictionary-entry-meaning" key={definition}>
              {definition}
            </span>
          ))}
          {hasMoreDefinitions ? <span className="dictionary-entry-more">...</span> : null}
        </span>
      </button>
    </article>
  );
}

/** 即使词性或释义缺失也允许用户收录词头并自行填写。 */
function normalizeDictionaryEntries(entries?: DictionaryEntry[]): NormalizedDictionaryEntry[] {
  return (entries ?? [])
    .map((entry) => ({
      ...entry,
      headword: entry.headword.trim(),
      phonetic: entry.phonetic?.trim() || null,
      audio_url: entry.audio_url?.trim() || null,
      part_of_speech: entry.part_of_speech.trim(),
      translations: normalizeStringList(entry.translations),
      definitions: normalizeStringList(entry.definitions),
      source: entry.source.trim(),
    }))
    .filter((entry) => entry.headword);
}

/** 去除词典数组中的空项。 */
function normalizeStringList(items?: string[]) {
  return (Array.isArray(items) ? items : [])
    .map((item) => item.trim())
    .filter(Boolean);
}

/** 中文界面使用常见词性的本地化名称。 */
function partOfSpeechLabel(value: string) {
  const normalized = value.trim().toLowerCase();
  // 词典区域服务中英互译，词性标签优先展示中文，避免和英文候选词混在一起。
  if (normalized === "adj." || normalized === "adj" || normalized === "adjective") return "形容词";
  if (normalized === "n." || normalized === "n" || normalized === "noun") return "名词";
  if (normalized === "v." || normalized === "v" || normalized === "verb") return "动词";
  if (normalized === "adv." || normalized === "adv" || normalized === "adverb") return "副词";
  return value;
}
