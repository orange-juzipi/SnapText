use super::{
    HistoryRecord, HistorySource, HistoryStore, Page, canonical_language, now_ms, row_to_record,
    source_to_str,
};
use crate::{Error, Result, pipeline::TranslationResult};
use rusqlite::params;
use serde::Deserialize;

/// 收藏版本只由原文、译文和目标语言决定，首次写入保留来源和元数据。
#[derive(Debug, Deserialize)]
pub struct FavoriteKey {
    /// 保留所有空格与换行的原文。
    pub source_text: String,
    /// 纯原文的译文使用空串。
    pub translated_text: String,
    /// 已完成翻译的实际目标语言。
    pub target_lang: String,
}

/// 收藏页的版本筛选。
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FavoriteKind {
    Original,
    Translated,
}

/// 空白译文按纯原文处理，丢弃当时工作台的目标语言偏好。
fn version<'a>(source: &str, translation: &'a str, target: &str) -> Result<(&'a str, String)> {
    if source.trim().is_empty() {
        return Err(Error::History("favorite source cannot be empty".into()));
    }
    if translation.trim().is_empty() {
        Ok(("", String::new()))
    } else {
        Ok((translation, canonical_language(target)?))
    }
}

impl HistoryStore {
    /// 收藏独立于历史，按版本唯一并保存首次收藏时的完整快照。
    pub(super) fn migrate_favorites(&self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS favorites (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at INTEGER NOT NULL,
                source TEXT NOT NULL,
                source_text TEXT NOT NULL,
                translated_text TEXT NOT NULL DEFAULT '',
                target_lang TEXT NOT NULL DEFAULT '',
                dictionary_json TEXT NOT NULL DEFAULT '[]',
                text_lines_json TEXT NOT NULL DEFAULT '[]',
                search_text TEXT NOT NULL,
                UNIQUE (source_text, translated_text, target_lang)
            );
            CREATE INDEX IF NOT EXISTS idx_favorites_time ON favorites(created_at DESC, id DESC);
            CREATE INDEX IF NOT EXISTS idx_favorites_source ON favorites(source, created_at DESC, id DESC);",
        )?;
        Ok(())
    }

    /// 通过显式目标状态增删，重复请求不会切换状态或覆盖已有收藏。
    pub fn set_favorite(&self, snapshot: &TranslationResult, favorite: bool) -> Result<()> {
        let source = &snapshot.source_text;
        let (translation, target) =
            version(source, &snapshot.translated_text, &snapshot.target_lang)?;
        let transaction = self.conn.unchecked_transaction()?;
        if favorite {
            let entries = if translation.is_empty() {
                &[][..]
            } else {
                &snapshot.dictionary_entries[..]
            };
            let dictionary =
                serde_json::to_string(entries).map_err(|err| Error::History(err.to_string()))?;
            let lines = serde_json::to_string(&snapshot.text_lines)
                .map_err(|err| Error::History(err.to_string()))?;
            transaction.execute(
                "INSERT INTO favorites (created_at, source, source_text, translated_text, target_lang, dictionary_json, text_lines_json, search_text)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(source_text, translated_text, target_lang) DO NOTHING",
                params![now_ms()?, source_to_str(&snapshot.source), source, translation, target, dictionary, lines,
                    format!("{}\0{}", source.to_lowercase(), translation.to_lowercase())],
            )?;
        } else {
            transaction.execute(
                "DELETE FROM favorites WHERE source_text = ?1 AND translated_text = ?2 AND target_lang = ?3",
                params![source, translation, target],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// 批量状态查询与传入顺序一一对应，不读取词典和图片行信息。
    pub fn get_favorite_states(&self, keys: &[FavoriteKey]) -> Result<Vec<bool>> {
        let mut statement = self.conn.prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM favorites WHERE source_text = ?1 AND translated_text = ?2 AND target_lang = ?3)",
        )?;
        keys.iter()
            .map(|key| {
                let (translation, target) =
                    version(&key.source_text, &key.translated_text, &key.target_lang)?;
                Ok(
                    statement.query_row(params![key.source_text, translation, target], |row| {
                        row.get(0)
                    })?,
                )
            })
            .collect()
    }

    /// 字面搜索使用保存时生成的 Unicode 小写文本，用户输入不作为 SQL 模式。
    pub fn search_favorites(
        &self,
        query: Option<&str>,
        source: Option<&HistorySource>,
        kind: Option<FavoriteKind>,
        page: usize,
    ) -> Result<Page<HistoryRecord>> {
        let keyword = query.unwrap_or_default().trim().to_lowercase();
        let translated = kind.map(|kind| matches!(kind, FavoriteKind::Translated));
        self.select_page(
            "id, created_at, source, source_text, target_lang, translated_text, dictionary_json, text_lines_json",
            "FROM favorites WHERE (?1 = '' OR instr(search_text, ?1) > 0)
             AND (?2 IS NULL OR source = ?2) AND (?3 IS NULL OR (translated_text <> '') = ?3)",
            "created_at DESC, id DESC", params![keyword, source.map(source_to_str), translated], page, row_to_record,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::{BBox, TextLine};

    /// 构造包含原文格式和校对行的图片快照。
    fn snapshot(translation: &str, target: &str) -> TranslationResult {
        TranslationResult {
            source: HistorySource::Image,
            source_text: "  Ä%_猫\n".into(),
            translated_text: translation.into(),
            target_lang: target.into(),
            dictionary_entries: vec![],
            text_lines: vec![TextLine {
                text: "Ä%_猫".into(),
                bbox: BBox {
                    x: 0,
                    y: 0,
                    width: 26,
                    height: 20,
                },
                confidence: 0.88,
            }],
        }
    }

    /// 跨窗口重复写入保留首次快照，语言别名映射到同一版本。
    #[test]
    fn favorite_versions_are_independent_idempotent_snapshots() {
        let store = HistoryStore::in_memory().unwrap();
        let original = snapshot("", "auto");
        store.set_favorite(&original, true).unwrap();
        let mut other = snapshot("", "en");
        other.source = HistorySource::Text;
        other.text_lines.clear();
        store.set_favorite(&other, true).unwrap();
        for (text, language) in [
            ("猫", "zh-CN"),
            ("猫", "zh_cn"),
            ("小猫", "zh"),
            ("猫", "ja"),
        ] {
            store.set_favorite(&snapshot(text, language), true).unwrap();
        }
        let found = store
            .search_favorites(Some("ä%_"), Some(&HistorySource::Image), None, 1)
            .unwrap();
        assert_eq!(found.total, 4);
        // 原文、译文之间的分隔符不能产生意外的字面匹配。
        for keyword in ["0", "\\"] {
            assert_eq!(
                store
                    .search_favorites(Some(keyword), None, None, 1)
                    .unwrap()
                    .total,
                0
            );
        }
        let saved = found.items.last().unwrap();
        assert_eq!(saved.text_lines, original.text_lines);
        assert_eq!(saved.source_text, original.source_text);
        assert_eq!(saved.target_lang, "");
        assert_eq!(
            store
                .search_favorites(Some("小猫"), None, Some(FavoriteKind::Translated), 1)
                .unwrap()
                .total,
            1
        );
        let keys = ["zh-Hans", "en"].map(|lang| FavoriteKey {
            source_text: original.source_text.clone(),
            translated_text: "猫".into(),
            target_lang: lang.into(),
        });
        assert_eq!(store.get_favorite_states(&keys).unwrap(), [true, false]);
        store.set_favorite(&other, false).unwrap();
        store.set_favorite(&other, false).unwrap();
        assert_eq!(
            store
                .search_favorites(None, None, Some(FavoriteKind::Original), 1)
                .unwrap()
                .total,
            0
        );
        assert_eq!(
            store.search_favorites(None, None, None, 1).unwrap().total,
            3
        );
    }

    /// 同一时间收藏的不同译文按编号稳定分页，删除末页唯一匹配项后回退。
    #[test]
    fn favorite_pages_keep_ties_and_clamp_after_removal() {
        let store = HistoryStore::in_memory().unwrap();
        for index in 0..51 {
            let item = snapshot(&format!("版本 {index}"), "zh_cn");
            store.set_favorite(&item, true).unwrap();
        }
        store.set_favorite(&snapshot("", ""), true).unwrap();
        store
            .conn
            .execute("UPDATE favorites SET created_at = 1", [])
            .unwrap();
        let translated = |page| {
            store
                .search_favorites(
                    None,
                    Some(&HistorySource::Image),
                    Some(FavoriteKind::Translated),
                    page,
                )
                .unwrap()
        };
        let first = translated(1);
        assert_eq!((first.total, first.items.len()), (51, 50));
        assert_eq!(first.items[0].translated_text, "版本 50");
        assert_eq!(first.items[49].translated_text, "版本 1");
        let last = translated(2);
        assert_eq!((last.page, last.items.len()), (2, 1));
        assert_eq!(last.items[0].translated_text, "版本 0");
        store
            .set_favorite(&snapshot("版本 0", "zh_cn"), false)
            .unwrap();
        let updated = translated(2);
        assert_eq!(
            (updated.page, updated.total, updated.items.len()),
            (1, 50, 50)
        );
    }

    /// 两个连接同时收藏同一原文时只写入一条，重启后仍保留。
    #[test]
    fn simultaneous_favorites_survive_reopen() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.sqlite3");
        let first = HistoryStore::open(&path).unwrap();
        let second = HistoryStore::open(&path).unwrap();
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for store in [first, second] {
                let ready = &barrier;
                scope.spawn(move || {
                    ready.wait();
                    store.set_favorite(&snapshot("", ""), true).unwrap();
                });
            }
        });
        let store = HistoryStore::open(path).unwrap();
        store.clear().unwrap();
        assert_eq!(
            store.search_favorites(None, None, None, 1).unwrap().total,
            1
        );
    }
}
