import { useQueryClient } from "@tanstack/react-query";
import { BookOpenCheck, BookPlus } from "lucide-react";
import { createContext, useContext, useRef, useState, type ReactNode } from "react";
import { LanguageCombobox } from "@/components/language-combobox";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { addVocabulary, updateVocabulary } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { labelsForLanguage } from "@/lib/labels";
import { languageDisplayName } from "@/lib/language";
import { refreshLibrary } from "@/lib/library";
import { useConfigQuery } from "@/lib/queries";
import type { DictionaryEntry, VocabularyDraft, VocabularyEntry } from "@/lib/types";
import { meanings } from "@/lib/vocabulary";

/** 展示词性、词典来源和完整释义。 */
export function WordMeanings({ entries }: {
  /** 保留首次收录以及合并的全部释义。 */
  entries: DictionaryEntry[];
}) {
  if (!entries.length) return null;
  return (
    <ul className="word-meanings">
      {entries.map((entry, index) => (
        <li key={index}>
          {entry.part_of_speech && <span className="word-pos">{entry.part_of_speech}</span>}
          <span dir="auto">{meanings(entry).join(" · ")}</span>
          {entry.source && <small>{entry.source}</small>}
        </li>
      ))}
    </ul>
  );
}

const EditorContext = createContext<((initial: VocabularyDraft | VocabularyEntry) => void) | null>(null);

/** 在选区和词典之外持有弹窗，后台翻译、重新固钉或切换页面时保留正在编辑的内容。 */
export function VocabularyEditorProvider({ children }: {
  /** 当前窗口中的收录和编辑入口。 */
  children: ReactNode;
}) {
  const [editing, setEditing] = useState<VocabularyDraft | VocabularyEntry | null>(null);
  return (
    <EditorContext.Provider value={setEditing}>
      {children}
      {editing && <VocabularyEditor initial={editing} onClose={() => setEditing(null)} />}
    </EditorContext.Provider>
  );
}

/** 打开当前窗口中的生词编辑器。 */
export function useVocabularyEditor() {
  const openEditor = useContext(EditorContext);
  if (!openEditor) throw new Error("Missing VocabularyEditorProvider");
  return openEditor;
}

/** 主窗口和固钉窗口都从点击时的词典或选区快照创建收录草稿。 */
export function AddWordButton({ draft, label, added }: {
  /** 选择的词条，可在弹窗中确认或修改。 */
  draft: VocabularyDraft;
  /** 选词或词典入口的说明。 */
  label: string;
  /** 当前词典项是否已收录，允许再次补充释义。 */
  added?: boolean;
}) {
  const labels = labelsForLanguage(useConfigQuery().data?.ui.language);
  const openEditor = useVocabularyEditor();
  const Icon = added ? BookOpenCheck : BookPlus;
  const title = added ? labels.wordAdded + " · " + labels.addAnotherSense : label;
  return (
    <Button type="button" className="add-word-action" size="icon" variant="ghost" data-added={added}
      title={title} aria-label={title} onClick={() => openEditor(draft)}>
      <Icon size={16} aria-hidden="true" />
    </Button>
  );
}

/** 收录和编辑都先确认具体语言，重名编辑必须由用户明确选择合并。 */
function VocabularyEditor({ initial, onClose }: {
  /** 新草稿或已存在记录，打开后始终编辑同一版本。 */
  initial: VocabularyDraft | VocabularyEntry;
  /** 关闭对话框并清理临时编辑内容。 */
  onClose: () => void;
}) {
  const config = useConfigQuery().data;
  const labels = labelsForLanguage(config?.ui.language);
  const client = useQueryClient();
  const existing = "id" in initial ? initial : null;
  const [draft, setDraft] = useState<VocabularyDraft>(() => ({
    word: initial.word,
    language: initial.language,
    definition: initial.definition,
    notes: initial.notes,
    dictionary_entries: initial.dictionary_entries,
  }));
  const [conflict, setConflict] = useState<VocabularyEntry | null>(null);
  const [message, setMessage] = useState("");
  const [saving, setSaving] = useState(false);
  const savingRef = useRef(false);
  const valid = Boolean(draft.word.trim() && draft.language && draft.language !== "auto");

  /** 独立检查保存中的同步双击，发生冲突时显示双方信息并等待确认。 */
  async function save(mergeWith?: number) {
    if (savingRef.current || !valid) return;
    savingRef.current = true;
    setSaving(true);
    setMessage("");
    try {
      if (existing) {
        const response = await updateVocabulary(existing.id, {
          kind: "edit", draft, updated_at: existing.updated_at, merge_with: mergeWith,
        });
        if (response.status === "conflict") {
          setConflict(response.entry);
          return;
        }
        if (response.status === "stale") {
          setMessage(labels.staleWord);
          await refreshLibrary(client, "vocabulary");
          return;
        }
      } else {
        await addVocabulary(draft);
      }
      await refreshLibrary(client, "vocabulary");
      onClose();
    } catch (error) {
      setMessage(errorMessage(error));
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  }

  return (
    <Dialog open onOpenChange={(open) => { if (!open && !saving) onClose(); }}>
      <DialogContent className="vocabulary-dialog" closeLabel={labels.close} aria-describedby={undefined}>
        <DialogHeader>
          <DialogTitle>{conflict ? labels.conflictingWord.replace("{word}", conflict.word) : existing ? labels.editWord : labels.addVocabulary}</DialogTitle>
        </DialogHeader>
        <form className="word-form" onSubmit={(event) => {
          event.preventDefault();
          void save(conflict?.id);
        }}>
          <div
            className="word-editor-fields"
            onFocus={(event) => {
              // 矮窗口中光标可见时浏览器仍可能裁掉输入框下半段，连同标签一起滚入视口。
              event.target.closest("label, .word-language")?.scrollIntoView({ block: "nearest" });
            }}
          >
            {conflict ? (
              <>
                <p className="text-sm text-muted-foreground">{labels.mergeExplanation}</p>
                {[conflict, draft].map((item, index) => {
                  // 同名冲突通常由改名或修改语言引起，展示两条记录修改前的身份和即将合并的内容。
                  const identity = index === 1 && existing ? existing : item;
                  return (
                    <div className="word-merge-preview" key={index}>
                      <strong dir="auto">{identity.word}</strong>
                      <span className="ml-2 text-sm text-muted-foreground">{languageDisplayName(identity.language, config?.ui.language)}</span>
                      <WordMeanings entries={item.dictionary_entries} />
                      {item.definition && <p dir="auto">{item.definition}</p>}
                      {item.notes && <p dir="auto">{item.notes}</p>}
                    </div>
                  );
                })}
              </>
            ) : (
              <>
                <div className="word-editor-heading">
                  <label>
                    {labels.word}
                    <Input value={draft.word} required autoFocus disabled={saving} dir="auto"
                      onChange={(event) => setDraft({ ...draft, word: event.target.value })} />
                  </label>
                  <div className="word-language">
                    <span>{labels.wordLanguage}</span>
                    <LanguageCombobox labels={labels} uiLanguage={config?.ui.language} value={draft.language}
                      ariaLabel={labels.wordLanguage} placeholder={labels.chooseLanguage}
                      onChange={(language) => setDraft({ ...draft, language })} />
                  </div>
                </div>
                {draft.dictionary_entries.length > 0 && (
                  <section className="word-editor-senses" aria-label={labels.wordDetails}>
                    <WordMeanings entries={draft.dictionary_entries} />
                  </section>
                )}
                <label>
                  {labels.personalDefinition}
                  <Textarea rows={2} value={draft.definition} disabled={saving} dir="auto"
                    onChange={(event) => setDraft({ ...draft, definition: event.target.value })} />
                </label>
                <label>
                  {labels.notes}
                  <Textarea rows={3} value={draft.notes} disabled={saving} dir="auto"
                    onChange={(event) => setDraft({ ...draft, notes: event.target.value })} />
                </label>
              </>
            )}
          </div>
          {message && <div role="alert" className="text-sm text-destructive">{message}</div>}
          <DialogFooter>
            <Button type="button" disabled={saving} onClick={onClose}>{labels.cancel}</Button>
            <Button type="submit" variant="primary" disabled={!valid || saving}>
              {conflict ? labels.mergeWords : labels.save}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
