use super::{HistoryStore, Page, canonical_language, now_ms, parse_metadata};
use crate::{Error, Result, translate::DictionaryEntry};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

const COLUMNS: &str =
    "id, word, language, dictionary_json, definition, notes, mastered, created_at, updated_at";

/// 查收录状态只传词头和已确认的语言，未知语言只检查同拼写词条。
#[derive(Debug, Deserialize)]
pub struct VocabularyKey {
    /// 词典原始词头。
    pub word: String,
    /// 词头的实际语言，未确定时留空。
    pub language: Option<String>,
}

/// 手动录入和词典收录使用相同的草稿。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VocabularyDraft {
    /// 第一次录入的单词或短语展示形式。
    pub word: String,
    /// 具体语言，禁止使用自动检测占位值。
    pub language: String,
    /// 各来源的词性、释义、音标与发音信息。
    pub dictionary_entries: Vec<DictionaryEntry>,
    /// 用户编辑的释义，可包含换行。
    pub definition: String,
    /// 用户笔记，可包含换行。
    pub notes: String,
}

/// 保留两类用户修改各自所需的最小数据，掌握状态不回写旧的笔记。
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VocabularyUpdate {
    Edit {
        /// 用户确认的编辑内容。
        draft: VocabularyDraft,
        /// 打开编辑器时的版本，避免覆盖另一窗口稍后录入的信息。
        updated_at: i64,
        /// 用户明确确认要合并到的目标记录。
        merge_with: Option<i64>,
    },
    Mastery {
        /// 按钮设置的最终状态。
        mastered: bool,
    },
}

/// 完整生词记录，持久化时保留首次收录时间。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VocabularyEntry {
    /// 稳定的主键。
    pub id: i64,
    /// 词条内容。
    #[serde(flatten)]
    pub data: VocabularyDraft,
    /// 用户手动标记的掌握状态。
    pub mastered: bool,
    /// 首次收录时间，单位毫秒。
    pub created_at: i64,
    /// 最后一次修改的时间和版本，单位毫秒。
    pub updated_at: i64,
}

/// 编辑冲突返回目标记录供确认，尚未修改任何一方。
#[derive(Debug, Serialize)]
#[serde(tag = "status", content = "entry", rename_all = "snake_case")]
pub enum VocabularyChange {
    Saved(VocabularyEntry),
    Conflict(VocabularyEntry),
    Stale(VocabularyEntry),
}

/// 将兼容字符、组合字符、空白和大小写归一化，只用于索引与查找。
fn normalized_word(value: &str) -> String {
    value
        .nfkc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// 逐行合并不同来源的用户内容，重复导入时保留已有展示和换行。
fn merge_text(current: &mut String, incoming: &str) {
    if current.trim().is_empty() {
        *current = incoming.to_owned();
        return;
    }
    for line in incoming.lines().filter(|line| !line.trim().is_empty()) {
        if !current.lines().any(|old| old.trim() == line.trim()) {
            if !current.ends_with('\n') {
                current.push('\n');
            }
            current.push_str(line);
        }
    }
}

/// 词性和来源相同时只补充尚未出现的有效释义。
fn merge_meanings(current: &mut Vec<String>, incoming: Vec<String>) {
    for meaning in incoming {
        let text = meaning.trim();
        if !text.is_empty() && !current.iter().any(|prior| prior.trim() == text) {
            current.push(text.to_owned());
        }
    }
}

/// 合并同一词典的同一词性，保留不同来源和不同读音。
fn merge_dictionary(current: &mut Vec<DictionaryEntry>, entries: Vec<DictionaryEntry>) {
    for mut entry in entries {
        entry.part_of_speech = entry.part_of_speech.trim().to_owned();
        entry.source = entry.source.trim().to_owned();
        entry.phonetic = entry.phonetic.filter(|value| !value.trim().is_empty());
        entry.audio_url = entry.audio_url.filter(|value| !value.trim().is_empty());
        let definitions = std::mem::take(&mut entry.definitions);
        let translations = std::mem::take(&mut entry.translations);
        let existing = current.iter_mut().find(|prior| {
            prior
                .part_of_speech
                .eq_ignore_ascii_case(&entry.part_of_speech)
                && prior.source == entry.source
                && (prior.phonetic.is_none()
                    || entry.phonetic.is_none()
                    || prior.phonetic == entry.phonetic)
        });
        let destination = if let Some(prior) = existing {
            prior.phonetic = prior.phonetic.take().or(entry.phonetic);
            prior.audio_url = prior.audio_url.take().or(entry.audio_url);
            prior
        } else {
            current.push(entry);
            current.last_mut().expect("刚插入的词典条目")
        };
        merge_meanings(&mut destination.definitions, definitions);
        merge_meanings(&mut destination.translations, translations);
    }
}

impl VocabularyDraft {
    /// 验证具体语言和有效词条，保留大小写和内部空白供展示。
    fn prepare(mut self) -> Result<Self> {
        self.word = self.word.trim().to_owned();
        if normalized_word(&self.word).is_empty() {
            return Err(Error::History("vocabulary word cannot be empty".into()));
        }
        self.language = canonical_language(&self.language)?;
        let entries = std::mem::take(&mut self.dictionary_entries);
        merge_dictionary(&mut self.dictionary_entries, entries);
        Ok(self)
    }

    /// 首次录入的展示拼写始终由目标记录决定。
    fn merge(&mut self, incoming: Self) {
        merge_text(&mut self.definition, &incoming.definition);
        merge_text(&mut self.notes, &incoming.notes);
        merge_dictionary(&mut self.dictionary_entries, incoming.dictionary_entries);
    }

    /// 搜索单词、用户释义、笔记、词性和词典内容，避免查询时反序列化整本生词。
    fn search_text(&self) -> String {
        let mut fields = vec![self.word.as_str(), &self.definition, &self.notes];
        for entry in &self.dictionary_entries {
            fields.push(&entry.part_of_speech);
            fields.extend(
                entry
                    .definitions
                    .iter()
                    .chain(&entry.translations)
                    .map(String::as_str),
            );
        }
        normalized_word(&fields.join("\0"))
    }
}

/// 只为当前页或即将合并的词条解析词典 JSON。
fn read_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<VocabularyEntry> {
    Ok(VocabularyEntry {
        id: row.get(0)?,
        data: VocabularyDraft {
            word: row.get(1)?,
            language: row.get(2)?,
            dictionary_entries: parse_metadata(row, 3)?,
            definition: row.get(4)?,
            notes: row.get(5)?,
        },
        mastered: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

impl HistoryStore {
    /// 词条独立保存，按语言和规范化词头唯一，索引覆盖常用筛选和排序。
    pub(super) fn migrate_vocabulary(&self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS vocabulary (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                word TEXT NOT NULL,
                normalized_word TEXT NOT NULL,
                language TEXT NOT NULL,
                dictionary_json TEXT NOT NULL DEFAULT '[]',
                definition TEXT NOT NULL DEFAULT '',
                notes TEXT NOT NULL DEFAULT '',
                mastered INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                search_text TEXT NOT NULL,
                UNIQUE (normalized_word, language)
            );
            CREATE INDEX IF NOT EXISTS idx_vocabulary_updated ON vocabulary(updated_at DESC, id DESC);
            CREATE INDEX IF NOT EXISTS idx_vocabulary_lang ON vocabulary(language, updated_at DESC, id DESC);
            CREATE INDEX IF NOT EXISTS idx_vocabulary_mastered ON vocabulary(mastered, updated_at DESC, id DESC);",
        )?;
        Ok(())
    }

    /// 查询单词、短语、笔记和释义，按更新时间和主键稳定排序。
    pub fn search_vocabulary(
        &self,
        query: Option<&str>,
        language: Option<&str>,
        mastered: Option<bool>,
        page: usize,
    ) -> Result<Page<VocabularyEntry>> {
        let language = language.map(canonical_language).transpose()?;
        let keyword = normalized_word(query.unwrap_or_default());
        self.select_page(
            COLUMNS,
            "FROM vocabulary WHERE (?1 = '' OR instr(search_text, ?1) > 0)
             AND (?2 IS NULL OR language = ?2) AND (?3 IS NULL OR mastered = ?3)",
            "updated_at DESC, id DESC",
            params![keyword, language, mastered],
            page,
            read_entry,
        )
    }

    /// 返回与词典词头顺序一致的收录标记，未知语言不用于生成持久化标识。
    pub fn get_vocabulary_states(&self, keys: &[VocabularyKey]) -> Result<Vec<bool>> {
        let mut query = self.conn.prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM vocabulary WHERE normalized_word = ?1 AND (?2 IS NULL OR language = ?2))",
        )?;
        keys.iter()
            .map(|key| {
                let language = key
                    .language
                    .as_deref()
                    .map(canonical_language)
                    .transpose()?;
                Ok(
                    query.query_row(params![normalized_word(&key.word), language], |row| {
                        row.get(0)
                    })?,
                )
            })
            .collect()
    }

    /// 同词由语言和规范化词头共同决定，读取后在同一事务内完成合并。
    fn vocabulary_match(&self, draft: &VocabularyDraft) -> Result<Option<VocabularyEntry>> {
        self.conn
            .query_row(
                &format!(
                    "SELECT {COLUMNS} FROM vocabulary WHERE normalized_word = ?1 AND language = ?2"
                ),
                params![normalized_word(&draft.word), draft.language],
                read_entry,
            )
            .optional()
            .map_err(Into::into)
    }

    /// 保存正文与搜索字段。单条记录在同毫秒内连续更新也能区分版本。
    fn write_vocabulary(&self, mut entry: VocabularyEntry) -> Result<VocabularyEntry> {
        let data = &entry.data;
        let dictionary = serde_json::to_string(&data.dictionary_entries)
            .map_err(|err| Error::History(err.to_string()))?;
        let now = now_ms()?;
        entry.updated_at = now.max(entry.updated_at + 1);
        if entry.id == 0 {
            entry.created_at = now;
        }
        self.conn.execute(
            "INSERT INTO vocabulary (id, word, normalized_word, language, dictionary_json, definition, notes, mastered, created_at, updated_at, search_text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET word = excluded.word, normalized_word = excluded.normalized_word,
               language = excluded.language, dictionary_json = excluded.dictionary_json, definition = excluded.definition,
               notes = excluded.notes, mastered = excluded.mastered, updated_at = excluded.updated_at, search_text = excluded.search_text",
            params![(entry.id != 0).then_some(entry.id), data.word, normalized_word(&data.word), data.language,
                dictionary, data.definition, data.notes, entry.mastered, entry.created_at, entry.updated_at, data.search_text()],
        )?;
        if entry.id == 0 {
            entry.id = self.conn.last_insert_rowid();
        }
        Ok(entry)
    }

    /// 写事务开始时即获取写入权，两个窗口同时收录也只追加缺失内容。
    pub fn add_vocabulary(&self, draft: VocabularyDraft) -> Result<VocabularyEntry> {
        let draft = draft.prepare()?;
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let entry = if let Some(mut existing) = self.vocabulary_match(&draft)? {
            existing.data.merge(draft);
            existing
        } else {
            VocabularyEntry {
                id: 0,
                data: draft,
                mastered: false,
                created_at: 0,
                updated_at: 0,
            }
        };
        let saved = self.write_vocabulary(entry)?;
        transaction.commit()?;
        Ok(saved)
    }

    /// 编辑冲突在用户确认前不写入，确认时重新检查目标编号及源记录版本。
    pub fn update_vocabulary(&self, id: i64, update: VocabularyUpdate) -> Result<VocabularyChange> {
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let mut current = transaction.query_row(
            &format!("SELECT {COLUMNS} FROM vocabulary WHERE id = ?1"),
            [id],
            read_entry,
        )?;
        match update {
            VocabularyUpdate::Mastery { mastered } => current.mastered = mastered,
            VocabularyUpdate::Edit {
                draft,
                updated_at,
                merge_with,
            } => {
                if current.updated_at != updated_at {
                    return Ok(VocabularyChange::Stale(current));
                }
                let mut draft = draft.prepare()?;
                if let Some(mut target) = self
                    .vocabulary_match(&draft)?
                    .filter(|other| other.id != id)
                {
                    if merge_with != Some(target.id) {
                        return Ok(VocabularyChange::Conflict(target));
                    }
                    target.data.merge(current.data);
                    target.data.merge(draft);
                    target.mastered |= current.mastered;
                    transaction.execute("DELETE FROM vocabulary WHERE id = ?1", [id])?;
                    current = target;
                } else {
                    if merge_with.is_some() {
                        return Ok(VocabularyChange::Stale(current));
                    }
                    merge_dictionary(
                        &mut draft.dictionary_entries,
                        current.data.dictionary_entries,
                    );
                    current.data = draft;
                }
            }
        }
        let saved = self.write_vocabulary(current)?;
        transaction.commit()?;
        Ok(VocabularyChange::Saved(saved))
    }

    /// 删除指定生词，已删除的记录允许重复请求。
    pub fn delete_vocabulary(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM vocabulary WHERE id = ?1", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        history::{HistorySource, NewHistoryRecord},
        pipeline::TranslationResult,
    };

    /// 自动生成测试词条，保留指定拼写。
    fn draft(word: &str, language: &str) -> VocabularyDraft {
        VocabularyDraft {
            word: word.into(),
            language: language.into(),
            ..Default::default()
        }
    }

    /// 构建不同来源和词性的释义。
    fn sense(source: &str, pos: &str, definition: &str) -> DictionaryEntry {
        DictionaryEntry {
            headword: "Café".into(),
            source: source.into(),
            part_of_speech: pos.into(),
            phonetic: Some("kæˈfeɪ".into()),
            audio_url: Some("https://example.com/cafe.mp3".into()),
            definitions: vec![definition.into()],
            translations: vec!["咖啡".into()],
        }
    }

    /// 验证兼容字符、组合音符、连续空格、语言别名和掌握状态。
    #[test]
    fn adding_variants_preserves_manual_fields_and_combines_senses() {
        let store = HistoryStore::in_memory().unwrap();
        let initial = VocabularyDraft {
            definition: "手写释义".into(),
            notes: "my note".into(),
            dictionary_entries: vec![sense("one", "noun", "coffee")],
            ..draft("  Café   au lait  ", "FR")
        };
        let saved = store.add_vocabulary(initial).unwrap();
        store
            .update_vocabulary(saved.id, VocabularyUpdate::Mastery { mastered: true })
            .unwrap();
        let more = VocabularyDraft {
            dictionary_entries: vec![
                sense("one", "noun", "drink"),
                sense("two", "noun", "coffee shop"),
                sense("one", "adj", "brown"),
            ],
            ..draft("ＣAFE\u{301}\tau\nLAIT", "fr")
        };
        store.add_vocabulary(more.clone()).unwrap();
        let merged = store.add_vocabulary(more).unwrap();
        assert_eq!(merged.data.word, "Café   au lait");
        assert_eq!(merged.id, saved.id);
        assert!(merged.mastered);
        assert_eq!(merged.created_at, saved.created_at);
        assert_eq!(merged.data.notes, "my note");
        assert_eq!(merged.data.definition, "手写释义");
        assert_eq!(merged.data.dictionary_entries.len(), 3);
        assert_eq!(
            merged.data.dictionary_entries[0].definitions,
            ["coffee", "drink"]
        );
        assert_eq!(merged.data.dictionary_entries[0].translations, ["咖啡"]);
        store.add_vocabulary(draft("café au lait", "en")).unwrap();
        assert_eq!(
            store.search_vocabulary(None, None, None, 1).unwrap().total,
            2
        );
        for term in ["手写释义", "CAFÉ au lait", "note", "brown", "咖啡", "shop"] {
            assert_eq!(
                store
                    .search_vocabulary(Some(term), Some("fr"), Some(true), 1)
                    .unwrap()
                    .items,
                std::slice::from_ref(&merged)
            );
        }
        let keys = [None, Some("de"), Some("FR")].map(|lang| VocabularyKey {
            word: "café au lait".into(),
            language: lang.map(String::from),
        });
        assert_eq!(
            store.get_vocabulary_states(&keys).unwrap(),
            [true, false, true]
        );
        assert!(store.add_vocabulary(draft("word", "auto")).is_err());
        assert!(store.add_vocabulary(draft(" ", "en")).is_err());
        store.add_vocabulary(draft("猫", "zh_CN")).unwrap();
        store.add_vocabulary(draft("猫", "zh-hans")).unwrap();
        assert_eq!(
            store
                .search_vocabulary(None, Some("zh"), None, 1)
                .unwrap()
                .total,
            1
        );
    }

    /// 冲突返回目标并保留双方数据，用户确认后在同一事务内完成合并。
    #[test]
    fn conflicting_edit_needs_confirmation_and_keeps_both_notes() {
        let store = HistoryStore::in_memory().unwrap();
        let matched = store
            .add_vocabulary(VocabularyDraft {
                notes: "target".into(),
                definition: "first".into(),
                ..draft("Read", "en")
            })
            .unwrap();
        let source = store
            .add_vocabulary(VocabularyDraft {
                notes: "source".into(),
                definition: "second".into(),
                ..draft("reader", "en")
            })
            .unwrap();
        let edit = |merge_with| VocabularyUpdate::Edit {
            draft: VocabularyDraft {
                notes: "edited".into(),
                definition: "third".into(),
                ..draft("READ", "en")
            },
            updated_at: source.updated_at,
            merge_with,
        };
        let conflict = store.update_vocabulary(source.id, edit(None)).unwrap();
        assert!(matches!(conflict, VocabularyChange::Conflict(ref item) if item == &matched));
        assert_eq!(
            store.vocabulary_match(&source.data).unwrap(),
            Some(source.clone())
        );
        let result = store
            .update_vocabulary(source.id, edit(Some(matched.id)))
            .unwrap();
        let VocabularyChange::Saved(entry) = result else {
            panic!("合并未生效")
        };
        assert_eq!(entry.id, matched.id);
        assert_eq!(entry.data.word, "Read");
        assert_eq!(entry.data.definition, "first\nsecond\nthird");
        assert_eq!(entry.data.notes, "target\nsource\nedited");
        assert_eq!(
            store.search_vocabulary(None, None, None, 1).unwrap().total,
            1
        );
        let stale = store
            .update_vocabulary(
                matched.id,
                VocabularyUpdate::Edit {
                    updated_at: matched.updated_at,
                    draft: matched.data,
                    merge_with: None,
                },
            )
            .unwrap();
        assert!(matches!(stale, VocabularyChange::Stale(_)));
        assert_eq!(store.vocabulary_match(&entry.data).unwrap(), Some(entry));
    }

    /// 不同窗口同时收录同一词时，重启后仍能读到双方的释义、笔记和词典信息。
    #[test]
    fn concurrent_additions_merge_across_connections() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.sqlite3");
        let first = HistoryStore::open(&path).unwrap();
        let second = HistoryStore::open(&path).unwrap();
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for (store, word, note, meaning) in [
                (first, "Café", "note A", "coffee"),
                (second, "  ＣAFE\u{301}", "note B", "coffee shop"),
            ] {
                let ready = &barrier;
                scope.spawn(move || {
                    let entry = VocabularyDraft {
                        definition: meaning.into(),
                        notes: note.into(),
                        dictionary_entries: vec![sense(note, "noun", meaning)],
                        ..draft(word, "fr")
                    };
                    ready.wait();
                    store.add_vocabulary(entry).unwrap();
                });
            }
        });
        let store = HistoryStore::open(path).unwrap();
        let page = store.search_vocabulary(None, None, None, 1).unwrap();
        assert_eq!(page.total, 1);
        let data = &page.items[0].data;
        assert_eq!(data.dictionary_entries.len(), 2);
        assert!(data.notes.lines().any(|line| line == "note A"));
        assert!(data.notes.lines().any(|line| line == "note B"));
        assert!(data.definition.lines().any(|line| line == "coffee"));
        assert!(data.definition.lines().any(|line| line == "coffee shop"));
    }

    /// 分页查询和清空历史互不干扰，重新打开升级过的数据库可恢复收藏和生词。
    #[test]
    fn library_survives_history_retention_and_reopen() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.sqlite3");
        let store = HistoryStore::open(&path).unwrap();
        store
            .set_favorite(
                &TranslationResult {
                    source: HistorySource::Text,
                    source_text: "old".into(),
                    target_lang: "fr".into(),
                    translated_text: "vieux".into(),
                    dictionary_entries: vec![],
                    text_lines: vec![],
                },
                true,
            )
            .unwrap();
        for index in 0..51 {
            store
                .add_vocabulary(draft(&format!("keep %_{index}"), "en"))
                .unwrap();
        }
        for index in 0..501 {
            store
                .insert(NewHistoryRecord {
                    source: HistorySource::Text,
                    source_text: format!("item {index}"),
                    target_lang: "en".into(),
                    translated_text: "item".into(),
                })
                .unwrap();
        }
        store.clear().unwrap();
        drop(store);
        let store = HistoryStore::open(&path).unwrap();
        assert!(store.recent(50).unwrap().is_empty());
        assert_eq!(
            store.search_favorites(None, None, None, 1).unwrap().total,
            1
        );
        let second = store
            .search_vocabulary(Some("%_"), None, Some(false), 2)
            .unwrap();
        assert_eq!(second.total, 51);
        assert_eq!(second.items.len(), 1);
        store.delete_vocabulary(second.items[0].id).unwrap();
        assert_eq!(
            store.search_vocabulary(None, None, None, 2).unwrap().page,
            1
        );
    }
}
