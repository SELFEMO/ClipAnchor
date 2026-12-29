// SQLite 持久化层：负责剪贴板历史记录、收藏去重合并与快捷输入条目的事务读写。
// SQLite persistence layer for clipboard history records, deduplication merges, and Quick Entry items.
use crate::{clipboard_service, models::{ClipItem, ClipKind, ClipRecord, HistoryRecord}, paths::DataPaths};
use chrono::{Duration, Utc};
use rusqlite::{params, Connection, TransactionBehavior};
#[cfg(any(target_os = "windows", target_os = "macos"))]
use rusqlite::OptionalExtension;

#[cfg(any(target_os = "windows", target_os = "macos"))]
#[derive(Clone, serde::Serialize)]
pub struct QuickEntry {
    pub id: String,
    pub text: String,
    pub position: i64,
}

#[derive(Clone, Debug)]
pub struct CaptureSaveOutcome {
    pub record: ClipRecord,
    pub was_duplicate: bool,
    pub retired: Vec<HistoryRecord>,
    pub merged_ids: Vec<String>,
}

// 打开剪贴板数据库并配置 5 秒忙等待超时，减少短时并发锁冲突。
// Opens the SQLite database with a 5-second busy timeout to tolerate brief lock contention.
fn conn(paths: &DataPaths) -> Result<Connection, String> {
    let db = Connection::open(&paths.database).map_err(|error| error.to_string())?;
    db.busy_timeout(std::time::Duration::from_secs(5)).map_err(|error| error.to_string())?;
    Ok(db)
}

// 初始化表结构与列迁移、回填内容哈希，并在事务内完成剪贴板捕获去重合并与批量导入。
// Initializes tables and column migrations, backfills content hashes, and executes transactional dedup merges and batch imports.
pub fn init(paths: &DataPaths) -> Result<(), String> {
    let mut connection = conn(paths)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&paths.database, std::fs::Permissions::from_mode(0o600)).map_err(|error| error.to_string())?;
    }
    let db = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|error| error.to_string())?;
    // 先迁移列再建索引，并一次提交，避免旧库在缺列处中断而无法升级。
    // Columns must migrate before indexes in one transaction so older databases cannot get stuck on missing columns.
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS records (
            id TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            summary TEXT NOT NULL,
            text_content TEXT,
            image_path TEXT,
            file_paths TEXT NOT NULL,
            bytes INTEGER NOT NULL,
            created_at TEXT NOT NULL,
            content_hash TEXT NOT NULL DEFAULT '',
            is_pinned INTEGER NOT NULL DEFAULT 0
        );"
    ).map_err(|error| error.to_string())?;
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS quick_entries (
            id TEXT PRIMARY KEY,
            text TEXT NOT NULL,
            position INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS quick_entries_position ON quick_entries(position);"
    ).map_err(|error| error.to_string())?;
    ensure_columns(&db)?;
    db.execute_batch("CREATE INDEX IF NOT EXISTS records_created_at ON records(created_at); CREATE INDEX IF NOT EXISTS records_is_pinned ON records(is_pinned);").map_err(|error| error.to_string())?;
    backfill_content_hash(&db)?;
    db.commit().map_err(|error| error.to_string())
}

// 按旧库实际缺失的列补齐收藏与哈希字段，保留已有历史。
// Adds only missing favorite and hash columns to preserve existing history.
fn ensure_columns(db: &Connection) -> Result<(), String> {
    let mut stmt = db.prepare("PRAGMA table_info(records)").map_err(|error| error.to_string())?;
    let columns = stmt.query_map([], |row| row.get::<_, String>(1)).map_err(|error| error.to_string())?;
    let mut has_pin_column = false;
    let mut has_hash_column = false;
    for column in columns {
        match column.map_err(|error| error.to_string())?.as_str() {
            "is_pinned" => has_pin_column = true,
            "content_hash" => has_hash_column = true,
            _ => {}
        }
    }
    if !has_pin_column {
        // 旧数据库需要无损迁移到收藏字段，否则用户升级后历史记录会因为缺列无法读取。
        // Existing databases need a non-destructive migration to the favorite column, otherwise history cannot be read after upgrading.
        db.execute("ALTER TABLE records ADD COLUMN is_pinned INTEGER NOT NULL DEFAULT 0", []).map_err(|error| error.to_string())?;
    }
    if !has_hash_column {
        // 内容哈希用于复制时后台去重；迁移旧库时给默认值，避免破坏已有历史结构。
        // Content hashes power background deduplication on copy; old databases receive a default value so existing history stays readable.
        db.execute("ALTER TABLE records ADD COLUMN content_hash TEXT NOT NULL DEFAULT ''", []).map_err(|error| error.to_string())?;
    }
    db.execute("CREATE INDEX IF NOT EXISTS records_content_hash ON records(kind, content_hash)", []).map_err(|error| error.to_string())?;
    Ok(())
}

// 写入和查重共用相同的数据库类型标识。
// Writes and duplicate lookups use the same database kind identifiers.
fn kind_to_string(kind: &ClipKind) -> &'static str {
    match kind {
        ClipKind::Text => "text",
        ClipKind::Image => "image",
        ClipKind::File => "file",
        ClipKind::Mixed => "mixed",
    }
}

fn string_to_kind(value: String) -> ClipKind {
    match value.as_str() {
        "image" => ClipKind::Image,
        "file" => ClipKind::File,
        "mixed" => ClipKind::Mixed,
        _ => ClipKind::Text,
    }
}

// 让缺少哈希或仍使用旧图片指纹的记录参与后续查重。
// Makes records with missing hashes or legacy image fingerprints eligible for later deduplication.
// 回填沿用存量记录的 FNV-1a 指纹规则，仅用于本地去重，不能用于安全或完整性验证。
// Backfill preserves the existing FNV-1a format for local deduplication only. Never use it for security or integrity checks.
fn backfill_content_hash(db: &Connection) -> Result<(), String> {
    // 仅重算旧式图片指纹，避免每次启动都解码已经迁移过的大量图片。
    // Recompute only legacy image fingerprints so startup does not repeatedly decode all migrated images.
    let mut stmt = db.prepare(
        "SELECT id, kind, text_content, image_path, file_paths FROM records WHERE content_hash = '' OR (kind = 'image' AND content_hash NOT GLOB 'image:[0-9]*x[0-9]*:*')"
    ).map_err(|error| error.to_string())?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, String>(4)?,
        ))
    }).map_err(|error| error.to_string())?;

    let mut pending = Vec::new();
    for row in rows {
        let (id, kind, text_content, image_path, file_paths_raw) = row.map_err(|error| error.to_string())?;
        if let Some(content_hash) = hash_existing_record(&kind, text_content, image_path, &file_paths_raw) {
            pending.push((id, content_hash));
        }
    }
    for (id, content_hash) in pending {
        // 回填旧记录的哈希后，后续复制同内容时才能刷新旧项并移动到最前面。
        // Backfilled hashes let later copies refresh older matches and move them to the front.
        db.execute("UPDATE records SET content_hash = ?1 WHERE id = ?2", params![content_hash, id]).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn hash_existing_record(kind: &str, text_content: Option<String>, image_path: Option<String>, file_paths_raw: &str) -> Option<String> {
    match kind {
        "image" => image_path
            .and_then(|path| clipboard_service::image_content_hash(&path).ok()),
        "file" => serde_json::from_str::<Vec<String>>(file_paths_raw)
            .ok()
            .map(|paths| clipboard_service::content_hash_for_paths(&paths)),
        _ => text_content.map(|text| clipboard_service::content_hash_for_bytes("text", text.as_bytes())),
    }
}

// 在查重前取得写事务，避免并发捕获分别插入相同内容。
// Acquires a write transaction before matching so concurrent captures cannot both insert the same content.
pub fn insert_or_refresh(paths: &DataPaths, item: &ClipItem) -> Result<CaptureSaveOutcome, String> {
    let mut connection = conn(paths)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|error| error.to_string())?;
    let outcome = save_in_transaction(&tx, item, false)?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(outcome)
}

fn matching_records(db: &Connection, item: &ClipItem) -> Result<Vec<HistoryRecord>, String> {
    if item.content_hash.is_empty() { return Ok(Vec::new()); }
    let mut stmt = db.prepare("SELECT id, kind, summary, text_content, image_path, file_paths, bytes, created_at, content_hash, is_pinned FROM records WHERE kind = ?1 AND content_hash = ?2 ORDER BY is_pinned DESC, created_at DESC").map_err(|error| error.to_string())?;
    let rows = stmt.query_map(params![kind_to_string(&item.kind), item.content_hash], row_to_record).map_err(|error| error.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())
}

// 在调用方事务内合并重复记录，并返回提交后可核查回收的旧资源。
// Merges duplicates in the caller’s transaction and returns retired resources for cleanup checks after commit.
fn save_in_transaction(db: &Connection, item: &ClipItem, preserve_id: bool) -> Result<CaptureSaveOutcome, String> {
    let duplicates = matching_records(db, item)?;
    let mut saved = item.clone();
    let mut retired = Vec::new();
    let mut merged_ids = Vec::new();
    // 编辑保留调用者正在追踪的身份；捕获则复用旧身份，收藏状态取并集以免合并丢失保护。
    // Edits preserve the identity being tracked; captures reuse an existing identity and merge favorites so protection is never lost.
    if !preserve_id {
        if let Some(existing) = duplicates.first() { saved.id = existing.id.clone(); }
    }
    if let Some(existing) = get_on(db, &saved.id)? { retired.push(existing); }
    if saved.kind == ClipKind::Image {
        if let Some(existing) = duplicates.iter().find(|record| {
            record.image_path.as_ref().is_some_and(|path| std::path::Path::new(path).is_file())
        }) {
            if item.image_path.is_some() && item.image_path != existing.image_path {
                retired.push(item.clone());
            }
            saved.image_path = existing.image_path.clone();
            saved.bytes = existing.bytes;
        }
    }
    for duplicate in &duplicates {
        saved.is_pinned |= duplicate.is_pinned;
        if duplicate.id != saved.id {
            db.execute("DELETE FROM records WHERE id = ?1", params![duplicate.id]).map_err(|error| error.to_string())?;
            merged_ids.push(duplicate.id.clone());
            retired.push(duplicate.clone());
        }
    }
    let file_paths = serde_json::to_string(&saved.file_paths).map_err(|error| error.to_string())?;
    db.execute("INSERT INTO records (id, kind, summary, text_content, image_path, file_paths, bytes, created_at, content_hash, is_pinned) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) ON CONFLICT(id) DO UPDATE SET kind=excluded.kind, summary=excluded.summary, text_content=excluded.text_content, image_path=excluded.image_path, file_paths=excluded.file_paths, bytes=excluded.bytes, created_at=excluded.created_at, content_hash=excluded.content_hash, is_pinned=excluded.is_pinned",
        params![saved.id, kind_to_string(&saved.kind), saved.summary, saved.text_content, saved.image_path, file_paths, saved.bytes, saved.created_at, saved.content_hash, saved.is_pinned as i32]).map_err(|error| error.to_string())?;
    Ok(CaptureSaveOutcome { record: saved, was_duplicate: !duplicates.is_empty(), retired, merged_ids })
}

// 保留被编辑记录的 ID，将改文与去重合并作为一次事务提交。
// Preserves the edited record ID and commits the text change and duplicate merge together.
pub fn update_text_with_merge(paths: &DataPaths, id: &str, text: &str) -> Result<CaptureSaveOutcome, String> {
    let mut connection = conn(paths)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|error| error.to_string())?;
    let mut item = get_on(&tx, id)?.ok_or_else(|| "Record not found".to_string())?;
    if item.kind != ClipKind::Text { return Err("Only text records can be edited".into()); }
    item.summary = text.chars().take(200).collect();
    item.text_content = Some(text.to_string());
    item.bytes = text.len() as i64;
    item.created_at = Utc::now().to_rfc3339();
    item.content_hash = clipboard_service::content_hash_for_bytes("text", text.as_bytes());
    let outcome = save_in_transaction(&tx, &item, true)?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(outcome)
}

// 整批记录共用一个事务，避免导入失败时只写入部分历史。
// Uses one transaction for the batch so a failed import cannot leave partial history.
pub fn import_batch(paths: &DataPaths, items: &[ClipItem]) -> Result<Vec<CaptureSaveOutcome>, String> {
    let mut connection = conn(paths)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|error| error.to_string())?;
    let mut outcomes = Vec::new();
    for item in items {
        let mut incoming = item.clone();
        // 导入的外部 ID 不是覆盖本机记录的授权；同内容合并，不同内容碰撞时分配新身份。
        // An imported ID does not authorize overwriting local content; equal content merges and differing collisions receive a new identity.
        if incoming.content_hash.is_empty() || get_on(&tx, &incoming.id)?.is_some_and(|existing| {
            existing.kind != incoming.kind || existing.content_hash != incoming.content_hash
        }) {
            incoming.id = uuid::Uuid::new_v4().to_string();
        }
        outcomes.push(save_in_transaction(&tx, &incoming, false)?);
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(outcomes)
}

pub fn image_paths(paths: &DataPaths) -> Result<Vec<String>, String> {
    let db = conn(paths)?;
    let mut stmt = db.prepare("SELECT DISTINCT image_path FROM records WHERE image_path IS NOT NULL").map_err(|error| error.to_string())?;
    let rows = stmt.query_map([], |row| row.get(0)).map_err(|error| error.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())
}

// 按收藏、类型与关键字检索历史，并通过递归 CTE 提取文件基名进行匹配。
// Queries history by favorite/kind/keyword, extracting file basenames via a recursive CTE.
pub fn list(paths: &DataPaths, query: &str, kind: &str, limit: u32) -> Result<Vec<HistoryRecord>, String> {
    let db = conn(paths)?;
    let (favorites, record_kind) = match kind {
        "all" => (false, None),
        "favorite" => (true, None),
        _ => match kind.strip_prefix("favorite:") {
            Some(filter) => (true, Some(filter)),
            None => (false, Some(kind)),
        },
    };
    let limit = if limit == 0 { -1 } else { i64::from(limit) };
    let mut stmt = db.prepare(
        "SELECT id, kind, summary, text_content, image_path, file_paths, bytes, created_at, content_hash, is_pinned
         FROM records
         WHERE (?1 = 0 OR is_pinned = 1) AND (?2 IS NULL OR kind = ?2)
           AND (?3 = '' OR instr(lower(summary), ?3) > 0 OR instr(lower(text_content), ?3) > 0
                OR (file_paths <> '[]' AND EXISTS (
                    WITH RECURSIVE names(name) AS (
                        SELECT rtrim(replace(value, char(92), '/'), '/')
                        FROM json_each(CASE WHEN json_valid(records.file_paths) THEN records.file_paths ELSE '[]' END)
                        UNION ALL
                        SELECT substr(name, instr(name, '/') + 1) FROM names WHERE instr(name, '/') > 0
                    )
                    SELECT 1 FROM names WHERE instr(name, '/') = 0 AND instr(lower(name), ?3) > 0
                )))
         ORDER BY created_at DESC LIMIT ?4"
    ).map_err(|error| error.to_string())?;
    let rows = stmt.query_map(params![favorites, record_kind, query.to_ascii_lowercase(), limit], row_to_record).map_err(|error| error.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub fn list_quick_entries(paths: &DataPaths, limit: Option<u32>) -> Result<Vec<QuickEntry>, String> {
    let db = conn(paths)?;
    let mut stmt = db.prepare("SELECT id, text, position FROM quick_entries ORDER BY position LIMIT ?1").map_err(|error| error.to_string())?;
    let rows = stmt.query_map(params![limit.map(i64::from).unwrap_or(-1)], row_to_quick_entry).map_err(|error| error.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn row_to_quick_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<QuickEntry> {
    Ok(QuickEntry { id: row.get(0)?, text: row.get(1)?, position: row.get(2)? })
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
// 前 10 位固定保留给快捷入口面板槽位；已满 10 条时将新条目插入第 11 位（溢出区首位）并顺延后续项，便于前端提示一键移入面板。
// Slots 1..=10 are reserved for the Quick Entry panel; once full, new items insert at position 11 (top of overflow) and shift later entries so the UI can offer one-click promotion.
pub fn create_quick_entry(paths: &DataPaths, text: &str) -> Result<QuickEntry, String> {
    if text.trim().is_empty() { return Err("Text cannot be empty".into()); }
    let mut connection = conn(paths)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|error| error.to_string())?;
    let position: i64 = tx.query_row("SELECT min(coalesce(max(position), 0) + 1, 11) FROM quick_entries", [], |row| row.get(0)).map_err(|error| error.to_string())?;
    tx.execute("UPDATE quick_entries SET position = position + 1 WHERE position >= ?1", params![position]).map_err(|error| error.to_string())?;
    let entry = QuickEntry { id: uuid::Uuid::new_v4().to_string(), text: text.to_string(), position };
    tx.execute("INSERT INTO quick_entries (id, text, position) VALUES (?1, ?2, ?3)", params![entry.id, entry.text, position]).map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(entry)
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub fn update_quick_entry(paths: &DataPaths, id: &str, text: &str) -> Result<QuickEntry, String> {
    if text.trim().is_empty() { return Err("Text cannot be empty".into()); }
    let db = conn(paths)?;
    db.query_row("UPDATE quick_entries SET text = ?1 WHERE id = ?2 RETURNING id, text, position", params![text, id], row_to_quick_entry)
        .optional().map_err(|error| error.to_string())?.ok_or_else(|| "Quick entry not found".to_string())
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub fn delete_quick_entry(paths: &DataPaths, id: &str) -> Result<(), String> {
    let mut connection = conn(paths)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|error| error.to_string())?;
    let position: i64 = tx.query_row("DELETE FROM quick_entries WHERE id = ?1 RETURNING position", params![id], |row| row.get(0))
        .optional().map_err(|error| error.to_string())?.ok_or_else(|| "Quick entry not found".to_string())?;
    tx.execute("UPDATE quick_entries SET position = position - 1 WHERE position > ?1", params![position]).map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
// 按目标锚点 before_id 平移区间 position，before_id 为 None 时移至列表末尾。
// Shifts position intervals to place the entry before before_id, or appends to the end when None.
pub fn move_quick_entry(paths: &DataPaths, id: &str, before_id: Option<&str>) -> Result<(), String> {
    let mut connection = conn(paths)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|error| error.to_string())?;
    let from = quick_entry_position(&tx, id)?;
    let to = if let Some(before_id) = before_id {
        let before = quick_entry_position(&tx, before_id)?;
        before - i64::from(from < before)
    } else {
        tx.query_row("SELECT max(position) FROM quick_entries", [], |row| row.get(0)).map_err(|error| error.to_string())?
    };
    if from == to { return Ok(()); }
    let shift = if from < to { -1 } else { 1 };
    tx.execute(
        "UPDATE quick_entries SET position = CASE WHEN id = ?1 THEN ?2 ELSE position + ?3 END
         WHERE position BETWEEN ?4 AND ?5",
        params![id, to, shift, from.min(to), from.max(to)],
    ).map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn quick_entry_position(db: &Connection, id: &str) -> Result<i64, String> {
    db.query_row("SELECT position FROM quick_entries WHERE id = ?1", params![id], |row| row.get(0))
        .optional().map_err(|error| error.to_string())?.ok_or_else(|| "Quick entry not found".to_string())
}

// 提供单条查询、收藏切换、按时间/选中集清理及全量清空，默认保留收藏记录除非显式强制删除。
// Provides single-row lookup, favorite toggling, age/selection pruning, and clear operations while preserving favorites unless forced.
pub fn get(paths: &DataPaths, id: &str) -> Result<Option<HistoryRecord>, String> {
    get_on(&conn(paths)?, id)
}

fn get_on(db: &Connection, id: &str) -> Result<Option<HistoryRecord>, String> {
    let mut stmt = db.prepare(
        "SELECT id, kind, summary, text_content, image_path, file_paths, bytes, created_at, content_hash, is_pinned FROM records WHERE id = ?1"
    ).map_err(|error| error.to_string())?;
    let mut rows = stmt.query(params![id]).map_err(|error| error.to_string())?;
    if let Some(row) = rows.next().map_err(|error| error.to_string())? {
        row_to_record(row).map(Some).map_err(|error| error.to_string())
    } else {
        Ok(None)
    }
}

fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryRecord> {
    let raw_kind: String = row.get(1)?;
    let raw_paths: String = row.get(5)?;
    let file_paths = serde_json::from_str(&raw_paths).unwrap_or_default();
    let pin_flag: i32 = row.get(9)?;
    Ok(HistoryRecord {
        id: row.get(0)?,
        kind: string_to_kind(raw_kind),
        summary: row.get(2)?,
        text_content: row.get(3)?,
        image_path: row.get(4)?,
        file_paths,
        bytes: row.get(6)?,
        created_at: row.get(7)?,
        content_hash: row.get(8)?,
        is_pinned: pin_flag != 0,
    })
}

pub fn set_pinned(paths: &DataPaths, id: &str, pinned: bool) -> Result<HistoryRecord, String> {
    let mut connection = conn(paths)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|error| error.to_string())?;
    tx.execute("UPDATE records SET is_pinned = ?1 WHERE id = ?2", params![pinned as i32, id]).map_err(|error| error.to_string())?;
    let result = get_on(&tx, id)?.ok_or_else(|| "Record not found".to_string())?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(result)
}

pub fn delete(paths: &DataPaths, ids: &[String]) -> Result<Vec<HistoryRecord>, String> { delete_selected(paths, Some(ids), None, true) }
pub fn delete_force(paths: &DataPaths, ids: &[String]) -> Result<Vec<HistoryRecord>, String> { delete_selected(paths, Some(ids), None, false) }
pub fn clear(paths: &DataPaths, preserve_pinned: bool) -> Result<Vec<HistoryRecord>, String> { delete_selected(paths, None, None, preserve_pinned) }
pub fn delete_older_than(paths: &DataPaths, days: u32, preserve_pinned: bool) -> Result<Vec<HistoryRecord>, String> {
    let duration = Duration::try_days(i64::from(days)).ok_or_else(|| "Invalid history age".to_string())?;
    let cutoff = Utc::now().checked_sub_signed(duration).ok_or_else(|| "Invalid history age".to_string())?.to_rfc3339();
    delete_selected(paths, None, Some(&cutoff), preserve_pinned)
}

fn delete_selected(paths: &DataPaths, ids: Option<&[String]>, cutoff: Option<&str>, preserve_pinned: bool) -> Result<Vec<HistoryRecord>, String> {
    let mut connection = conn(paths)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|error| error.to_string())?;
    // 选择和删除处于同一写事务，确保资源清理集合确实对应已删除记录而不是已被收藏的旧快照。
    // Selection and deletion share a write transaction so resource cleanup receives deleted rows rather than stale snapshots of newly favorited records.
    let (filter, value) = match ids {
        Some(ids) => ("id IN (SELECT value FROM json_each(?2))", Some(serde_json::to_string(ids).map_err(|error| error.to_string())?)),
        None => ("?2 IS NULL OR julianday(created_at) < julianday(?2)", cutoff.map(str::to_owned)),
    };
    let deleted = {
        let mut stmt = tx.prepare(&format!(
            "DELETE FROM records WHERE (?1 = 0 OR is_pinned = 0) AND ({filter})
             RETURNING id, kind, summary, text_content, image_path, file_paths, bytes, created_at, content_hash, is_pinned"
        )).map_err(|error| error.to_string())?;
        let rows = stmt.query_map(params![preserve_pinned, value], row_to_record).map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?
    };
    tx.commit().map_err(|error| error.to_string())?;
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_store::TestStore;
    fn text(id: &str, value: &str, pinned: bool) -> ClipItem {
        ClipItem { id: id.into(), kind: ClipKind::Text, summary: value.into(), text_content: Some(value.into()), image_path: None, file_paths: Vec::new(), bytes: value.len() as i64, created_at: Utc::now().to_rfc3339(), content_hash: clipboard_service::content_hash_for_bytes("text", value.as_bytes()), is_pinned: pinned }
    }
    #[test]
    fn legacy_columns_migrate_before_dependent_indexes() {
        for (pin_exists, hash_exists) in [(false, false), (true, false), (false, true), (true, true)] {
            let store = TestStore::new();
            std::fs::remove_file(&store.state.paths.database).unwrap();
            let db = conn(&store.state.paths).unwrap();
            let suffix = format!("{}{}", if pin_exists { ", is_pinned INTEGER NOT NULL DEFAULT 0" } else { "" }, if hash_exists { ", content_hash TEXT NOT NULL DEFAULT ''" } else { "" });
            db.execute_batch(&format!("CREATE TABLE records (id TEXT PRIMARY KEY, kind TEXT NOT NULL, summary TEXT NOT NULL, text_content TEXT, image_path TEXT, file_paths TEXT NOT NULL, bytes INTEGER NOT NULL, created_at TEXT NOT NULL{suffix}); INSERT INTO records (id,kind,summary,text_content,file_paths,bytes,created_at) VALUES ('old','text','hello','hello','[]',5,'2026-10-24T00:00:00+00:00');")).unwrap();
            drop(db);
            init(&store.state.paths).unwrap(); init(&store.state.paths).unwrap();
            let record = get(&store.state.paths, "old").unwrap().unwrap();
            assert_eq!(record.text_content.as_deref(), Some("hello"));
            assert!(!record.content_hash.is_empty());
        }
    }
    #[test]
    fn legacy_image_hash_gains_dimensions_without_changing_record_identity() {
        let store = TestStore::new();
        let path = store.state.paths.resources.join("legacy.png");
        image::RgbaImage::from_pixel(2, 4, image::Rgba([0, 0, 0, 0])).save(&path).unwrap();
        let mut record = text("legacy-image", "unused", true);
        record.kind = ClipKind::Image; record.text_content = None; record.image_path = Some(path.to_string_lossy().to_string());
        record.content_hash = clipboard_service::content_hash_for_bytes("image", &[0; 32]);
        insert_or_refresh(&store.state.paths, &record).unwrap();
        init(&store.state.paths).unwrap(); init(&store.state.paths).unwrap();
        let migrated = get(&store.state.paths, "legacy-image").unwrap().unwrap();
        assert!(migrated.is_pinned);
        assert_eq!(migrated.content_hash, clipboard_service::content_hash_for_image(2, 4, &[0; 32]));
    }
    #[test]
    fn editing_into_duplicate_preserves_edited_identity_and_favorite_union() {
        let store = TestStore::new();
        insert_or_refresh(&store.state.paths, &text("a", "alpha", false)).unwrap();
        insert_or_refresh(&store.state.paths, &text("b", "beta", true)).unwrap();
        let outcome = update_text_with_merge(&store.state.paths, "a", "beta").unwrap();
        assert_eq!(outcome.record.id, "a"); assert!(outcome.record.is_pinned);
        assert_eq!(outcome.merged_ids, vec!["b"]);
        assert!(get(&store.state.paths, "b").unwrap().is_none());
        assert_eq!(get(&store.state.paths, "a").unwrap().unwrap().text_content.as_deref(), Some("beta"));
    }
    #[test]
    fn import_rolls_back_earlier_writes_when_later_row_fails() {
        let store = TestStore::new();
        conn(&store.state.paths).unwrap().execute_batch("CREATE TRIGGER reject_import BEFORE INSERT ON records WHEN NEW.text_content = 'reject' BEGIN SELECT RAISE(ABORT, 'injected failure'); END;").unwrap();
        assert!(import_batch(&store.state.paths, &[text("a", "accepted", false), text("b", "reject", false)]).is_err());
        assert!(list(&store.state.paths, "", "all", 0).unwrap().is_empty());
    }
    #[test]
    fn protected_records_are_not_returned_for_resource_cleanup() {
        let store = TestStore::new();
        insert_or_refresh(&store.state.paths, &text("a", "protected", true)).unwrap();
        assert!(delete(&store.state.paths, &["a".into()]).unwrap().is_empty());
        assert!(get(&store.state.paths, "a").unwrap().is_some());
    }
}
