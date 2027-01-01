use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::MutexGuard,
};

use snaptext_core::{
    Error, Result,
    history::{
        FavoriteKey, FavoriteKind, HistoryRecord, HistorySource, HistoryStore, Page,
        VocabularyChange, VocabularyDraft, VocabularyEntry, VocabularyKey, VocabularyUpdate,
    },
    pipeline::TranslationResult,
};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::AppState;

/// 读取同一连接，避免窗口间的写操作交错。
fn store(state: &AppState) -> Result<MutexGuard<'_, HistoryStore>> {
    state
        .history
        .lock()
        .map_err(|err| Error::History(err.to_string()))
}

/// 所有分页接口使用从一开始的页码，分页大小由存储层统一限制。
#[tauri::command]
pub fn search_history_page(
    state: State<'_, AppState>,
    query: Option<String>,
    source: Option<HistorySource>,
    from: Option<i64>,
    to: Option<i64>,
    page: usize,
) -> Result<Page<HistoryRecord>> {
    store(&state)?.search_history_page(query.as_deref(), source.as_ref(), from, to, page)
}

/// 仅允许两种文本格式，目标路径由桌面端生成。
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Markdown,
    Json,
}

/// 在下载目录内写完临时文件后再发布，重名时保留用户原有文件。
fn write_export(directory: &Path, content: &str, format: ExportFormat) -> Result<PathBuf> {
    let extension = match format {
        ExportFormat::Markdown => "md",
        ExportFormat::Json => "json",
    };
    std::fs::create_dir_all(directory)?;
    let mut temp = tempfile::NamedTempFile::new_in(directory)?;
    temp.write_all(content.as_bytes())?;
    temp.as_file().sync_all()?;
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|err| Error::Io(err.to_string()))?
        .as_millis();
    let mut file = temp;
    let mut suffix = 0;
    loop {
        let counter = if suffix == 0 {
            String::new()
        } else {
            format!("-{suffix}")
        };
        let path = directory.join(format!("snaptext-history-{timestamp}{counter}.{extension}"));
        match file.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => {
                file = err.file;
                suffix += 1;
            }
            Err(err) => return Err(err.error.into()),
        }
    }
}

/// 使用平台下载路径，完成实际写入后才向界面返回文件名。
#[tauri::command]
pub async fn export_history(
    app: AppHandle,
    content: String,
    format: ExportFormat,
) -> Result<PathBuf> {
    let directory = app
        .path()
        .download_dir()
        .map_err(|err| Error::Io(err.to_string()))?;
    tauri::async_runtime::spawn_blocking(move || write_export(&directory, &content, format))
        .await
        .map_err(|err| Error::Io(err.to_string()))?
}

/// 按收藏时间翻页，来源和内容类型独立筛选。
#[tauri::command]
pub fn search_favorites(
    state: State<'_, AppState>,
    query: Option<String>,
    source: Option<HistorySource>,
    kind: Option<FavoriteKind>,
    page: usize,
) -> Result<Page<HistoryRecord>> {
    store(&state)?.search_favorites(query.as_deref(), source.as_ref(), kind, page)
}

/// 提交成功后再通知所有窗口，通知失败不影响已提交的收藏。
#[tauri::command]
pub fn set_favorite(
    app: AppHandle,
    state: State<'_, AppState>,
    snapshot: TranslationResult,
    favorite: bool,
) -> Result<()> {
    store(&state)?.set_favorite(&snapshot, favorite)?;
    let _ = app.emit("snaptext://favorites-changed", ());
    Ok(())
}

/// 根据同一页的版本标识批量查询收藏状态。
#[tauri::command]
pub fn get_favorite_states(
    state: State<'_, AppState>,
    keys: Vec<FavoriteKey>,
) -> Result<Vec<bool>> {
    store(&state)?.get_favorite_states(&keys)
}

/// 查询一页生词，可按关键字、语言和掌握状态组合筛选。
#[tauri::command]
pub fn search_vocabulary(
    state: State<'_, AppState>,
    query: Option<String>,
    language: Option<String>,
    mastered: Option<bool>,
    page: usize,
) -> Result<Page<VocabularyEntry>> {
    store(&state)?.search_vocabulary(query.as_deref(), language.as_deref(), mastered, page)
}

/// 合并同语言词条后广播变更，词典入口同步显示收录状态。
#[tauri::command]
pub fn add_vocabulary(
    app: AppHandle,
    state: State<'_, AppState>,
    draft: VocabularyDraft,
) -> Result<VocabularyEntry> {
    let entry = store(&state)?.add_vocabulary(draft)?;
    let _ = app.emit("snaptext://vocabulary-changed", ());
    Ok(entry)
}

/// 只对真正提交的编辑广播变更，重名和过期状态交由编辑器处理。
#[tauri::command]
pub fn update_vocabulary(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    update: VocabularyUpdate,
) -> Result<VocabularyChange> {
    let change = store(&state)?.update_vocabulary(id, update)?;
    if matches!(change, VocabularyChange::Saved(_)) {
        let _ = app.emit("snaptext://vocabulary-changed", ());
    }
    Ok(change)
}

/// 删除后同步各窗口的词典标记和生词列表。
#[tauri::command]
pub fn delete_vocabulary(app: AppHandle, state: State<'_, AppState>, id: i64) -> Result<()> {
    store(&state)?.delete_vocabulary(id)?;
    let _ = app.emit("snaptext://vocabulary-changed", ());
    Ok(())
}

/// 一次查询词典面板中所有可见词头的收录标记。
#[tauri::command]
pub fn get_vocabulary_states(
    state: State<'_, AppState>,
    keys: Vec<VocabularyKey>,
) -> Result<Vec<bool>> {
    store(&state)?.get_vocabulary_states(&keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 真实临时目录验证 UTF-8 内容、扩展名及连续导出的文件不会互相覆盖。
    #[test]
    fn both_history_export_formats_are_saved_to_disk() {
        let directory = tempfile::tempdir().unwrap();
        for (format, extension, content) in [
            (ExportFormat::Json, "json", r#"[{"source_text":"你好"}]"#),
            (ExportFormat::Markdown, "md", "## 日文\n\n  かな\n\n漢字"),
        ] {
            let path = write_export(directory.path(), content, format).unwrap();
            let second = write_export(directory.path(), "next", format).unwrap();
            assert_ne!(path, second);
            assert_eq!(path.extension().unwrap(), extension);
            assert_eq!(std::fs::read_to_string(path).unwrap(), content);
            assert_eq!(std::fs::read_to_string(second).unwrap(), "next");
        }
    }
}
