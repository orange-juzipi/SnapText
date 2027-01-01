import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { BookOpen, Check, Circle, Pencil, Plus, Trash2 } from "lucide-react";
import { useWorkspaceState } from "@/app/workspace-state";
import { ListenButton } from "@/components/library-actions";
import { ListSearch, PagedList, usePageFilters } from "@/components/paged-list";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/select";
import { useVocabularyEditor, WordMeanings } from "@/components/vocabulary-editor";
import { deleteVocabulary, searchVocabulary, updateVocabulary } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { labelsForLanguage } from "@/lib/labels";
import { GOOGLE_TRANSLATE_LANGUAGES, languageDisplayName } from "@/lib/language";
import { refreshLibrary } from "@/lib/library";
import { PAGE_SIZE, useConfigQuery } from "@/lib/queries";
import type { VocabularyEntry } from "@/lib/types";
import { wordDraft } from "@/lib/vocabulary";

/** 生词的查询、分页、手动添加和编辑共享同一个窗口级列表状态。 */
export function VocabularyPage() {
  const language = useConfigQuery().data?.ui.language;
  const labels = labelsForLanguage(language);
  const defaults = { language: "", status: "" };
  const { filters, filter, keyword, setPage, waiting } = usePageFilters("vocabulary", defaults);
  const openEditor = useVocabularyEditor();
  const { query, language: wordLanguage, status, page } = filters;
  const filtered = Boolean(keyword || wordLanguage || status);
  const words = useQuery({
    queryKey: ["vocabulary", "page", keyword, wordLanguage, status, page, PAGE_SIZE],
    queryFn: () => searchVocabulary(page, keyword, wordLanguage, status ? status === "mastered" : undefined),
    enabled: !waiting,
  });

  return (
    <section className="history-card" aria-label={labels.vocabulary}>
      <div className="history-filter-stack">
        <h1 className="sr-only">{labels.vocabulary}</h1>
        <div className="history-toolbar" role="search">
          <ListSearch label={labels.wordSearch} value={query} onChange={(value) => filter({ query: value })} />
          <Select className="word-language-filter" aria-label={labels.wordLanguage} value={wordLanguage} onChange={(event) => filter({ language: event.target.value })}>
            <option value="">{labels.allLanguages}</option>
            {GOOGLE_TRANSLATE_LANGUAGES.map((item) => (
              <option key={item.code} value={item.code}>{language === "en" ? item.englishName : item.chineseName}</option>
            ))}
          </Select>
          <Select aria-label={labels.mastery} value={status} onChange={(event) => filter({ status: event.target.value })}>
            <option value="">{labels.allMastery}</option>
            <option value="learning">{labels.learning}</option>
            <option value="mastered">{labels.mastered}</option>
          </Select>
          <Button variant="primary" onClick={() => openEditor(wordDraft())}>
            <Plus size={15} aria-hidden="true" />{labels.addWord}
          </Button>
        </div>
      </div>
      <PagedList labels={labels} page={page} setPage={setPage} waiting={waiting} result={words} icon={BookOpen} empty={
        <>
          <strong className="text-sm">{filtered ? labels.historySearchEmpty : labels.emptyVocabulary}</strong>
          {filtered ? (
            <Button variant="ghost" size="sm" onClick={() => filter({ ...defaults, query: "" })}>{labels.viewAll}</Button>
          ) : <p className="mt-1 text-sm text-muted-foreground">{labels.vocabularyHint}</p>}
        </>
      }>
        {words.data?.items.map((item) => (
          <WordRow key={item.id} item={item} onEdit={() => openEditor(item)} />
        ))}
      </PagedList>
    </section>
  );
}

/** 展示词条的全部来源、用户内容与学习状态，朗读采用词条语言。 */
function WordRow({ item, onEdit }: {
  /** 当前页完整生词记录。 */
  item: VocabularyEntry;
  /** 以当前版本打开编辑器。 */
  onEdit: () => void;
}) {
  const uiLanguage = useConfigQuery().data?.ui.language;
  const labels = labelsForLanguage(uiLanguage);
  const client = useQueryClient();
  const { showError } = useWorkspaceState();
  const phonetics = [...new Set(item.dictionary_entries.map((entry) => entry.phonetic).filter(Boolean))];
  const audio = item.dictionary_entries.find((entry) => entry.audio_url)?.audio_url;
  const masteryLabel = item.mastered ? labels.markLearning : labels.markMastered;
  const mutation = useMutation({
    /** 独立修改掌握状态，防止状态按钮覆盖另一窗口新添加的词典内容。 */
    mutationFn: async (action: "delete" | "mastery") => {
      if (action === "delete") await deleteVocabulary(item.id);
      else await updateVocabulary(item.id, { kind: "mastery", mastered: !item.mastered });
    },
    onSuccess: () => refreshLibrary(client, "vocabulary"),
    onError: (error) => showError(errorMessage(error)),
  });
  const locale = uiLanguage === "en" ? "en-US" : "zh-CN";
  const updated = new Date(item.updated_at);
  const created = new Date(item.created_at);

  /** 删除确认中展示具体词条，避免误删其他同形异义词。 */
  function remove() {
    if (window.confirm(labels.confirmDeleteWord.replace("{word}", item.word))) mutation.mutate("delete");
  }

  return (
    <li className="history-record word-record">
      <header className="history-record-header">
        <div className="word-title">
          <h2 dir="auto">{item.word}</h2>
          {phonetics.length > 0 && <span>/{phonetics.join(" / ")}/</span>}
          <ListenButton text={item.word} lang={item.language} audioUrl={audio} label={labels.playWord} />
        </div>
        <div className="history-record-actions">
          <Button variant="ghost" size="sm" aria-pressed={item.mastered} aria-label={masteryLabel} title={masteryLabel}
            disabled={mutation.isPending} onClick={() => mutation.mutate("mastery")}>
            {item.mastered ? <Check size={14} /> : <Circle size={12} />}{item.mastered ? labels.mastered : labels.learning}
          </Button>
          <Button size="icon" variant="ghost" aria-label={labels.editWord} title={labels.editWord} onClick={onEdit} disabled={mutation.isPending}>
            <Pencil size={14} />
          </Button>
          <Button size="icon" variant="ghost" aria-label={labels.deleteWord} title={labels.deleteWord} onClick={remove} disabled={mutation.isPending}>
            <Trash2 size={14} />
          </Button>
        </div>
      </header>
      <WordMeanings entries={item.dictionary_entries} />
      {item.definition && <p className="word-definition" dir="auto">{item.definition}</p>}
      {item.notes && <p className="word-notes" dir="auto">{item.notes}</p>}
      <footer>
        <span>{languageDisplayName(item.language, uiLanguage)}</span>
        <time dateTime={created.toISOString()} title={created.toLocaleString(locale)}>{labels.dateAdded} {created.toLocaleDateString(locale)}</time>
        {item.updated_at !== item.created_at && (
          <time dateTime={updated.toISOString()} title={updated.toLocaleString(locale)}>{labels.dateUpdated} {updated.toLocaleDateString(locale)}</time>
        )}
      </footer>
    </li>
  );
}
