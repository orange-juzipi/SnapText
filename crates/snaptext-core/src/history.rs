use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::{Error, Result, ocr::TextLine, translate::DictionaryEntry};

mod favorites;
mod vocabulary;
pub use favorites::{FavoriteKey, FavoriteKind};
pub use vocabulary::{
    VocabularyChange, VocabularyDraft, VocabularyEntry, VocabularyKey, VocabularyUpdate,
};

const MAX_HISTORY_RECORDS: usize = 500;
const PAGE_SIZE: usize = 50;

/// 以一为起点的分页结果，空列表也返回第一页。
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Page<T> {
    /// 当前页记录。
    pub items: Vec<T>,
    /// 满足所有条件的记录总数。
    pub total: usize,
    /// 按当前总数修正后的页码。
    pub page: usize,
    /// 每页最大记录数。
    pub page_size: usize,
}

impl<T> Page<T> {
    /// 删除末页或切换筛选后返回最近的有效页，先限制页码再计算偏移。
    fn new(total: usize, page: usize, page_size: usize) -> Self {
        Self {
            items: Vec::new(),
            total,
            page: page.clamp(1, total.div_ceil(page_size).max(1)),
            page_size,
        }
    }

    /// 只有修正后的页码可用于数据库偏移。
    fn offset(&self) -> usize {
        (self.page - 1) * self.page_size
    }
}

#[derive(Debug)]
pub struct HistoryStore {
    /// 历史、收藏和生词本共用同一个本地数据库连接。
    conn: Connection,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub struct HistoryRecord {
    /// 数据库记录标识。
    pub id: i64,
    /// 创建时间，单位为 Unix 毫秒。
    pub created_at: i64,
    /// 原文的实际来源。
    pub source: HistorySource,
    /// 完整原文。
    pub source_text: String,
    /// 译文使用的目标语言。
    pub target_lang: String,
    /// 完整译文。
    pub translated_text: String,
    /// 与这次翻译一起持久化的词典释义。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dictionary_entries: Vec<DictionaryEntry>,
    /// OCR 行坐标和置信度；旧记录默认为空。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text_lines: Vec<TextLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HistorySource {
    Text,
    Screenshot,
    Selection,
    Image,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NewHistoryRecord {
    /// 原文获取方式。
    pub source: HistorySource,
    /// 保留格式的原文。
    pub source_text: String,
    /// 实际目标语言。
    pub target_lang: String,
    /// 已成功得到的译文。
    pub translated_text: String,
}

impl HistoryStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        if let Some(parent) = path.as_ref().parent() {
            std::fs::create_dir_all(parent)?;
        }

        let conn = Connection::open(path)?;
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    pub fn in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    /// 保存不包含 OCR 或词典元信息的文本记录。
    pub fn insert(&self, record: NewHistoryRecord) -> Result<HistoryRecord> {
        self.insert_with_metadata(record, &[], &[])
    }

    /// 将翻译内容及对应的 OCR、词典数据一起写入同一条记录。
    pub fn insert_with_metadata(
        &self,
        record: NewHistoryRecord,
        dictionary_entries: &[DictionaryEntry],
        text_lines: &[TextLine],
    ) -> Result<HistoryRecord> {
        self.insert_translation(record, dictionary_entries, text_lines, None)
    }

    /// 按工作区请求编号去重，旧入口没有编号时每次翻译都保留一条记录。
    pub fn insert_translation(
        &self,
        record: NewHistoryRecord,
        dictionary_entries: &[DictionaryEntry],
        text_lines: &[TextLine],
        request_id: Option<&str>,
    ) -> Result<HistoryRecord> {
        validate_record(&record)?;
        if request_id.is_some_and(|id| id.trim().is_empty()) {
            return Err(Error::History(
                "translation request id cannot be empty".to_owned(),
            ));
        }
        let dictionary_json = serde_json::to_string(dictionary_entries)
            .map_err(|err| Error::History(err.to_string()))?;
        let text_lines_json =
            serde_json::to_string(text_lines).map_err(|err| Error::History(err.to_string()))?;

        let created_at = now_ms()?;
        // 插入、清理旧记录和读回属于同一次确认，任一步失败都可安全重试。
        let transaction = self.conn.unchecked_transaction()?;
        let inserted = transaction.execute(
            "INSERT INTO history (created_at, source, source_text, target_lang, translated_text, dictionary_json, text_lines_json, request_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(request_id) DO NOTHING",
            params![
                created_at,
                source_to_str(&record.source),
                record.source_text,
                record.target_lang,
                record.translated_text,
                dictionary_json,
                text_lines_json,
                request_id,
            ],
        )?;
        let id = if inserted == 0 {
            transaction.query_row(
                "SELECT id FROM history WHERE request_id = ?1",
                [request_id],
                |row| row.get(0),
            )?
        } else {
            self.prune()?;
            transaction.last_insert_rowid()
        };
        let saved = self
            .get(id)?
            .ok_or_else(|| Error::History("inserted history record was not found".to_owned()))?;
        transaction.commit()?;
        Ok(saved)
    }

    pub fn recent(&self, limit: usize) -> Result<Vec<HistoryRecord>> {
        self.search(None, None, limit)
    }

    /// Returns recent records matching an optional text and source filter.
    pub fn search(
        &self,
        query: Option<&str>,
        source: Option<&HistorySource>,
        limit: usize,
    ) -> Result<Vec<HistoryRecord>> {
        self.search_with_dates(query, source, None, None, limit)
    }

    /// 旧列表接口和全量导出与分页共用同一组筛选条件和排序。
    pub fn search_with_dates(
        &self,
        query: Option<&str>,
        source: Option<&HistorySource>,
        created_after: Option<i64>,
        created_before: Option<i64>,
        limit: usize,
    ) -> Result<Vec<HistoryRecord>> {
        let limit = limit.min(MAX_HISTORY_RECORDS);
        if limit == 0 {
            return Ok(Vec::new());
        }

        Ok(self
            .history_window(query, source, created_after, created_before, 1, limit)?
            .items)
    }

    /// 先匹配日期、来源及文字，再按稳定顺序读取当前页的详细数据。
    pub fn search_history_page(
        &self,
        query: Option<&str>,
        source: Option<&HistorySource>,
        from: Option<i64>,
        to: Option<i64>,
        page: usize,
    ) -> Result<Page<HistoryRecord>> {
        self.history_window(query, source, from, to, page, PAGE_SIZE)
    }

    /// 最近 500 条以内用 Rust 做 Unicode 字面匹配，避免 SQLite LIKE 改写通配符。
    fn history_window(
        &self,
        query: Option<&str>,
        source: Option<&HistorySource>,
        from: Option<i64>,
        to: Option<i64>,
        page: usize,
        page_size: usize,
    ) -> Result<Page<HistoryRecord>> {
        let transaction = self.conn.unchecked_transaction()?;
        let keyword = query.unwrap_or_default().trim().to_lowercase();
        let ids = {
            let mut statement = transaction.prepare_cached(
                "SELECT id, source_text, translated_text FROM (
                    SELECT id, created_at, source, source_text, translated_text FROM history
                    ORDER BY created_at DESC, id DESC LIMIT ?1
                 )
                 WHERE (?2 IS NULL OR source = ?2)
                   AND (?3 IS NULL OR created_at >= ?3)
                   AND (?4 IS NULL OR created_at <= ?4)
                 ORDER BY created_at DESC, id DESC",
            )?;
            let mut rows = statement.query(params![
                MAX_HISTORY_RECORDS as i64,
                source.map(source_to_str),
                from,
                to
            ])?;
            let mut ids = Vec::new();
            while let Some(row) = rows.next()? {
                if keyword.is_empty()
                    || row.get::<_, String>(1)?.to_lowercase().contains(&keyword)
                    || row.get::<_, String>(2)?.to_lowercase().contains(&keyword)
                {
                    ids.push(row.get::<_, i64>(0)?);
                }
            }
            ids
        };
        let mut result = Page::new(ids.len(), page, page_size);
        let offset = result.offset();
        let selected = &ids[offset..(offset + page_size).min(ids.len())];
        if !selected.is_empty() {
            // 最多 500 个绑定值，一条查询按原排序读取当前页或完整导出所需的元信息。
            let placeholders = vec!["?"; selected.len()].join(",");
            let mut statement = transaction.prepare(&format!(
                "SELECT id, created_at, source, source_text, target_lang, translated_text, dictionary_json, text_lines_json
                 FROM history WHERE id IN ({placeholders}) ORDER BY created_at DESC, id DESC"
            ))?;
            result.items = statement
                .query_map(params_from_iter(selected), row_to_record)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
        }
        transaction.commit()?;
        Ok(result)
    }

    /// 长期保留的两个列表只取一页，计数和正文读取共享同一事务快照。
    fn select_page<T>(
        &self,
        columns: &str,
        from_where: &str,
        ordering: &str,
        filters: &[&dyn rusqlite::ToSql],
        page: usize,
        read: fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Page<T>> {
        // 查询片段仅由内部常量提供，所有用户输入都经绑定参数传递。
        let transaction = self.conn.unchecked_transaction()?;
        let count =
            transaction.query_row(&format!("SELECT count(*) {from_where}"), filters, |row| {
                row.get::<_, i64>(0)
            })?;
        let mut result = Page::new(count as usize, page, PAGE_SIZE);
        let offset = result.offset() as i64;
        let mut parameters = filters.to_vec();
        parameters.push(&offset);
        result.items = transaction
            .prepare_cached(&format!(
                "SELECT {columns} {from_where} ORDER BY {ordering} LIMIT {PAGE_SIZE} OFFSET ?"
            ))?
            .query_map(parameters.as_slice(), read)?
            .collect::<rusqlite::Result<_>>()?;
        transaction.commit()?;
        Ok(result)
    }

    /// Deletes one history record; deleting an already absent id is idempotent.
    pub fn delete(&self, id: i64) -> Result<()> {
        if id <= 0 {
            return Err(Error::History("history id must be positive".to_owned()));
        }
        self.conn
            .execute("DELETE FROM history WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Removes all persisted history records.
    pub fn clear(&self) -> Result<()> {
        self.conn.execute("DELETE FROM history", [])?;
        Ok(())
    }

    /// 兼容升级现有历史数据库，并保留旧记录的空元信息默认值。
    fn migrate(&self) -> Result<()> {
        let transaction = self.conn.unchecked_transaction()?;
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS history (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at      INTEGER NOT NULL,
                source          TEXT NOT NULL,
                source_text     TEXT NOT NULL,
                target_lang     TEXT NOT NULL,
                translated_text TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_history_created_at ON history(created_at DESC);",
        )?;
        let mut statement = self.conn.prepare("PRAGMA table_info(history)")?;
        let columns = statement
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        for column in ["dictionary_json", "text_lines_json"] {
            if !columns.iter().any(|existing| existing == column) {
                self.conn.execute_batch(&format!(
                    "ALTER TABLE history ADD COLUMN {column} TEXT NOT NULL DEFAULT '[]'"
                ))?;
            }
        }
        // SQLite 允许唯一索引中存在多个 NULL，历史版本写入的记录可以原样保留。
        if !columns.iter().any(|column| column == "request_id") {
            self.conn
                .execute_batch("ALTER TABLE history ADD COLUMN request_id TEXT")?;
        }
        self.conn.execute_batch(
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_history_request_id ON history(request_id)",
        )?;
        self.migrate_favorites()?;
        self.migrate_vocabulary()?;
        transaction.commit()?;
        Ok(())
    }

    /// 确认翻译后按主键读回已保存的记录及元信息。
    fn get(&self, id: i64) -> Result<Option<HistoryRecord>> {
        self.conn
            .prepare_cached(
                "SELECT id, created_at, source, source_text, target_lang, translated_text, dictionary_json, text_lines_json
                 FROM history WHERE id = ?1",
            )?
            .query_row([id], row_to_record)
            .optional()
            .map_err(Into::into)
    }

    fn prune(&self) -> Result<()> {
        // SQLite keeps the newest records and removes anything beyond the v1 cap.
        self.conn.execute(
            "DELETE FROM history
             WHERE id NOT IN (
                SELECT id FROM history ORDER BY created_at DESC, id DESC LIMIT ?1
             )",
            [MAX_HISTORY_RECORDS as i64],
        )?;
        Ok(())
    }
}

/// 收藏和生词使用相同的语言代码，对齐桌面端的中英文别名。
fn canonical_language(input: &str) -> Result<String> {
    let code = input.trim().to_ascii_lowercase().replace('_', "-");
    let normalized = match code.as_str() {
        "zh" | "zh-hans" | "zh-cn" => "zh_cn",
        "zh-hant" | "zh-tw" => "zh_tw",
        "iw" => "he",
        "jw" => "jv",
        "mni-mtei" => "mni-Mtei",
        "" | "auto" | "und" => {
            return Err(Error::History("a specific language is required".into()));
        }
        _ => &code,
    };
    Ok(normalized.to_owned())
}

/// 将数据库行及 JSON 元信息还原为完整历史记录。
fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryRecord> {
    let source: String = row.get(2)?;
    Ok(HistoryRecord {
        id: row.get(0)?,
        created_at: row.get(1)?,
        source: str_to_source(&source).map_err(|err| {
            rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(err))
        })?,
        source_text: row.get(3)?,
        target_lang: row.get(4)?,
        translated_text: row.get(5)?,
        dictionary_entries: parse_metadata(row, 6)?,
        text_lines: parse_metadata(row, 7)?,
    })
}

/// 将元信息解析错误关联到实际数据库列，避免静默丢弃坏数据。
fn parse_metadata<T: serde::de::DeserializeOwned>(
    row: &rusqlite::Row<'_>,
    index: usize,
) -> rusqlite::Result<T> {
    let json: String = row.get(index)?;
    serde_json::from_str(&json).map_err(|err| {
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, Box::new(err))
    })
}

fn validate_record(record: &NewHistoryRecord) -> Result<()> {
    if record.source_text.trim().is_empty() {
        return Err(Error::History("source text cannot be empty".to_owned()));
    }
    if record.target_lang.trim().is_empty() {
        return Err(Error::History("target language cannot be empty".to_owned()));
    }
    if record.translated_text.trim().is_empty() {
        return Err(Error::History("translated text cannot be empty".to_owned()));
    }
    Ok(())
}

fn now_ms() -> Result<i64> {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|err| Error::History(err.to_string()))?;
    Ok(duration.as_millis() as i64)
}

fn source_to_str(source: &HistorySource) -> &'static str {
    match source {
        HistorySource::Text => "text",
        HistorySource::Screenshot => "screenshot",
        HistorySource::Selection => "selection",
        HistorySource::Image => "image",
    }
}

fn str_to_source(source: &str) -> std::result::Result<HistorySource, InvalidHistorySource> {
    match source {
        "text" => Ok(HistorySource::Text),
        "screenshot" => Ok(HistorySource::Screenshot),
        "selection" => Ok(HistorySource::Selection),
        "image" => Ok(HistorySource::Image),
        _ => Err(InvalidHistorySource(source.to_owned())),
    }
}

#[derive(Debug, thiserror::Error)]
#[error("invalid history source: {0}")]
struct InvalidHistorySource(String);

#[cfg(test)]
mod tests {
    use super::*;

    fn record(index: usize) -> NewHistoryRecord {
        NewHistoryRecord {
            source: HistorySource::Selection,
            source_text: format!("source {index}"),
            target_lang: "en".to_owned(),
            translated_text: format!("translated {index}"),
        }
    }

    fn insert_raw_record_with_timestamp(store: &HistoryStore, index: usize, created_at: i64) {
        store
            .conn
            .execute(
                "INSERT INTO history (created_at, source, source_text, target_lang, translated_text)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    created_at,
                    source_to_str(&HistorySource::Selection),
                    format!("source {index}"),
                    "en",
                    format!("translated {index}"),
                ],
            )
            .expect("insert timestamped record");
    }

    #[test]
    fn inserts_and_reads_recent_records() {
        let store = HistoryStore::in_memory().expect("history store");
        store.insert(record(1)).expect("insert record 1");
        store.insert(record(2)).expect("insert record 2");

        let recent = store.recent(10).expect("recent history");

        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].source_text, "source 2");
        assert_eq!(recent[1].source_text, "source 1");
    }

    #[test]
    fn recent_uses_row_id_as_tiebreaker_when_timestamps_match() {
        let store = HistoryStore::in_memory().expect("history store");
        for index in 1..=3 {
            insert_raw_record_with_timestamp(&store, index, 42);
        }

        let recent = store.recent(10).expect("recent history");

        assert_eq!(recent.len(), 3);
        assert_eq!(recent[0].source_text, "source 3");
        assert_eq!(recent[1].source_text, "source 2");
        assert_eq!(recent[2].source_text, "source 1");
    }

    #[test]
    fn clear_removes_all_records() {
        let store = HistoryStore::in_memory().expect("history store");
        store.insert(record(1)).expect("insert record");
        store.clear().expect("clear history");

        assert!(store.recent(10).expect("recent history").is_empty());
    }

    #[test]
    fn keeps_only_latest_five_hundred_records() {
        let store = HistoryStore::in_memory().expect("history store");
        for index in 0..(MAX_HISTORY_RECORDS + 25) {
            store.insert(record(index)).expect("insert record");
        }

        let recent = store
            .recent(MAX_HISTORY_RECORDS + 25)
            .expect("recent history");

        assert_eq!(recent.len(), MAX_HISTORY_RECORDS);
        assert_eq!(recent.first().expect("newest").source_text, "source 524");
        assert_eq!(recent.last().expect("oldest kept").source_text, "source 25");
        assert!(
            recent
                .iter()
                .all(|record| record.source_text != "source 24")
        );
    }

    #[test]
    fn prune_keeps_newest_row_ids_when_timestamps_match() {
        let store = HistoryStore::in_memory().expect("history store");
        for index in 0..(MAX_HISTORY_RECORDS + 10) {
            insert_raw_record_with_timestamp(&store, index, 42);
        }

        store.prune().expect("prune history");
        let recent = store
            .recent(MAX_HISTORY_RECORDS + 10)
            .expect("recent history");

        assert_eq!(recent.len(), MAX_HISTORY_RECORDS);
        assert_eq!(
            recent.first().expect("newest").source_text,
            format!("source {}", MAX_HISTORY_RECORDS + 9)
        );
        assert_eq!(recent.last().expect("oldest kept").source_text, "source 10");
        assert!(recent.iter().all(|record| record.source_text != "source 9"));
    }

    #[test]
    fn recent_limit_is_capped_to_history_retention_size() {
        let store = HistoryStore::in_memory().expect("history store");
        for index in 0..(MAX_HISTORY_RECORDS + 1) {
            store.insert(record(index)).expect("insert record");
        }

        let recent = store
            .recent(MAX_HISTORY_RECORDS * 2)
            .expect("recent history");

        assert_eq!(recent.len(), MAX_HISTORY_RECORDS);
        assert_eq!(recent.first().expect("newest").source_text, "source 500");
        assert_eq!(recent.last().expect("oldest kept").source_text, "source 1");
    }

    #[test]
    fn insert_rejects_empty_translated_text() {
        let store = HistoryStore::in_memory().expect("history store");
        let mut record = record(1);
        record.translated_text = " \n\t".to_owned();

        let err = store.insert(record).expect_err("empty translated text");

        assert!(err.to_string().contains("translated text cannot be empty"));
        assert!(store.recent(10).expect("recent history").is_empty());
    }

    #[test]
    fn insert_rejects_empty_source_text() {
        let store = HistoryStore::in_memory().expect("history store");
        let mut record = record(1);
        record.source_text = " \n\t".to_owned();

        let err = store.insert(record).expect_err("empty source text");

        assert!(err.to_string().contains("source text cannot be empty"));
        assert!(store.recent(10).expect("recent history").is_empty());
    }

    #[test]
    fn insert_rejects_empty_target_language() {
        let store = HistoryStore::in_memory().expect("history store");
        let mut record = record(1);
        record.target_lang = " \n\t".to_owned();

        let err = store.insert(record).expect_err("empty target language");

        assert!(err.to_string().contains("target language cannot be empty"));
        assert!(store.recent(10).expect("recent history").is_empty());
    }

    #[test]
    fn recent_zero_returns_no_records() {
        let store = HistoryStore::in_memory().expect("history store");
        store.insert(record(1)).expect("insert record");

        let recent = store.recent(0).expect("recent history");

        assert!(recent.is_empty());
    }

    /// Verifies text and source filters are applied before the result limit.
    #[test]
    fn search_filters_text_and_source() {
        let store = HistoryStore::in_memory().expect("history store");
        store
            .insert(NewHistoryRecord {
                source: HistorySource::Selection,
                source_text: "Hello from selection".to_owned(),
                target_lang: "zh_cn".to_owned(),
                translated_text: "来自划词".to_owned(),
            })
            .expect("selection record");
        store
            .insert(NewHistoryRecord {
                source: HistorySource::Image,
                source_text: "Hello from image".to_owned(),
                target_lang: "zh_cn".to_owned(),
                translated_text: "来自图片".to_owned(),
            })
            .expect("image record");

        let records = store
            .search(Some("IMAGE"), Some(&HistorySource::Image), 10)
            .expect("filtered history");

        assert_eq!(records.len(), 1);
        assert_eq!(records[0].source, HistorySource::Image);
    }

    /// Verifies that the optional date range is inclusive and does not alter the default search API.
    #[test]
    fn search_with_dates_filters_created_at_range() {
        let store = HistoryStore::in_memory().expect("history store");
        insert_raw_record_with_timestamp(&store, 1, 100);
        insert_raw_record_with_timestamp(&store, 2, 200);
        insert_raw_record_with_timestamp(&store, 3, 300);

        let records = store
            .search_with_dates(None, None, Some(100), Some(200), 10)
            .expect("dated history");

        assert_eq!(
            records
                .iter()
                .map(|record| record.created_at)
                .collect::<Vec<_>>(),
            [200, 100]
        );
    }

    /// Verifies deleting a record leaves unrelated history intact.
    #[test]
    fn delete_removes_only_requested_record() {
        let store = HistoryStore::in_memory().expect("history store");
        let first = store.insert(record(1)).expect("first record");
        let second = store.insert(record(2)).expect("second record");

        store.delete(first.id).expect("delete first record");

        let records = store.recent(10).expect("remaining history");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].id, second.id);
    }

    #[test]
    fn recent_rejects_invalid_source_values_from_storage() {
        let store = HistoryStore::in_memory().expect("history store");
        store
            .conn
            .execute(
                "INSERT INTO history (created_at, source, source_text, target_lang, translated_text)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![1_i64, "clipboard", "hello", "fr", "bonjour"],
            )
            .expect("insert malformed record");

        let err = store.recent(10).expect_err("invalid history source");

        assert!(err.to_string().contains("invalid history source"));
    }
    /// 重试同一确认只能写一次，用户主动重译相同文字则是一次新请求。
    #[test]
    fn confirmation_is_idempotent_per_translation_request() {
        let store = HistoryStore::in_memory().expect("history");
        let first = store
            .insert_translation(record(1), &[], &[], Some("first"))
            .expect("first");
        let retry = store
            .insert_translation(record(1), &[], &[], Some("first"))
            .expect("retry");
        let next = store
            .insert_translation(record(1), &[], &[], Some("next"))
            .expect("next");
        assert_eq!(first, retry);
        assert_ne!(first.id, next.id);
        assert!(
            store
                .insert_translation(record(1), &[], &[], Some(" "))
                .is_err()
        );
        assert_eq!(store.recent(10).expect("records"), vec![next, first]);
    }

    /// 模拟数据库在插入后报告失败，整次事务应回滚并允许按原请求编号重试。
    #[test]
    fn failed_write_rolls_back_before_idempotent_retry() {
        let store = HistoryStore::in_memory().unwrap();
        store
            .conn
            .execute_batch(
                "CREATE TRIGGER fail_save AFTER INSERT ON history
             BEGIN SELECT RAISE(FAIL, 'history write interrupted'); END;",
            )
            .unwrap();
        assert!(
            store
                .insert_translation(record(1), &[], &[], Some("save"))
                .is_err()
        );
        assert!(store.recent(10).unwrap().is_empty());
        store.conn.execute_batch("DROP TRIGGER fail_save").unwrap();
        for _ in 0..2 {
            store
                .insert_translation(record(1), &[], &[], Some("save"))
                .unwrap();
        }
        assert_eq!(store.recent(10).unwrap().len(), 1);
    }

    /// 原有数据库升级后仍可读取旧记录，新记录的元信息跨重新打开保存。
    #[test]
    fn legacy_history_migrates_and_metadata_survives_reopen() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let path = temp.path().join("history.sqlite");
        let connection = Connection::open(&path).expect("legacy connection");
        connection
            .execute_batch(
                "CREATE TABLE history (
            id INTEGER PRIMARY KEY AUTOINCREMENT, created_at INTEGER NOT NULL,
            source TEXT NOT NULL, source_text TEXT NOT NULL,
            target_lang TEXT NOT NULL, translated_text TEXT NOT NULL);
            INSERT INTO history VALUES (1, 1, 'text', 'old', 'en', 'legacy');",
            )
            .expect("legacy schema");
        drop(connection);
        let store = HistoryStore::open(&path).expect("migrate history");
        let legacy = store.recent(1).expect("legacy history");
        assert!(legacy[0].text_lines.is_empty());
        assert!(legacy[0].dictionary_entries.is_empty());
        let line = TextLine {
            text: "scanned".into(),
            bbox: crate::ocr::BBox {
                x: 2,
                y: 3,
                width: 70,
                height: 12,
            },
            confidence: 0.72,
        };
        let entry = DictionaryEntry {
            headword: "scanned".into(),
            phonetic: None,
            audio_url: None,
            part_of_speech: "verb".into(),
            translations: vec!["扫描".into()],
            definitions: vec![],
            source: "test".into(),
        };
        let inserted = store
            .insert_with_metadata(
                record(2),
                std::slice::from_ref(&entry),
                std::slice::from_ref(&line),
            )
            .expect("metadata insert");
        drop(store);
        let reopened = HistoryStore::open(&path).expect("reopen history");
        let restored = reopened.recent(1).expect("restored history");
        assert_eq!(restored[0].id, inserted.id);
        assert_eq!(restored[0].text_lines, vec![line]);
        assert_eq!(restored[0].dictionary_entries, vec![entry]);
    }

    /// 分页覆盖空列表、边界、末页删除、同毫秒排序和最大保留量。
    #[test]
    fn history_pages_clamp_to_retained_rows() {
        let store = HistoryStore::in_memory().unwrap();
        let last = || {
            store
                .search_history_page(None, None, None, None, usize::MAX)
                .unwrap()
        };
        assert_eq!((last().page, last().total), (1, 0));
        for index in 1..=501 {
            store.insert(record(index)).unwrap();
            if [1, 50, 51, 500, 501].contains(&index) {
                let result = last();
                let count = index.min(500);
                assert_eq!(result.total, count);
                assert_eq!(result.page, count.div_ceil(50));
                assert_eq!(result.items.len(), (count - 1) % 50 + 1);
            }
        }
        store
            .conn
            .execute("UPDATE history SET created_at = 123", [])
            .unwrap();
        assert_eq!(last().items.last().unwrap().id, 2);
        store
            .conn
            .execute("DELETE FROM history WHERE id <= 50", [])
            .unwrap();
        assert_eq!(last().items.len(), 1);
        store.delete(last().items[0].id).unwrap();
        assert_eq!(last().page, 9);
    }

    /// 全量导出和三页数据相同，只读取当前页 JSON，通配符按普通字符处理。
    #[test]
    fn history_export_matches_literal_unicode_filter_across_pages() {
        let store = HistoryStore::in_memory().unwrap();
        for index in 0..127 {
            let mut item = record(index);
            item.translated_text = if index == 0 {
                "ÄB".into()
            } else {
                "Ä%_".into()
            };
            store.insert(item).unwrap();
        }
        let query = Some("ä%_");
        let all = store
            .search_with_dates(query, None, None, None, 500)
            .unwrap();
        assert_eq!(all.len(), 126);
        let mut paged = Vec::new();
        for page in 1..=3 {
            let result = store
                .search_history_page(query, None, None, None, page)
                .unwrap();
            assert_eq!(result.total, 126);
            paged.extend(result.items);
        }
        assert_eq!(paged, all);
        store
            .conn
            .execute(
                "UPDATE history SET dictionary_json = 'bad' WHERE id = 2",
                [],
            )
            .unwrap();
        assert!(
            store
                .search_history_page(query, None, None, None, 1)
                .is_ok()
        );
        assert!(
            store
                .search_history_page(query, None, None, None, 3)
                .is_err()
        );
    }
}
