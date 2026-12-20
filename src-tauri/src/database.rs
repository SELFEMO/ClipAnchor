use crate::{clipboard_service, models::{ClipItem, ClipKind, ClipRecord, HistoryRecord}, paths::DataPaths, resource_store};
use chrono::{Duration, Utc};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::{fs, path::Path};

#[derive(Clone, Debug)]
pub struct CaptureSaveOutcome {
    pub record: ClipRecord,
    pub was_duplicate: bool,
    pub retired: Vec<HistoryRecord>,
    pub merged_ids: Vec<String>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct QuickEntry {
    pub id: String,
    pub text: String,
}

fn conn(paths: &DataPaths) -> Result<Connection, String> {
    let db = Connection::open(&paths.database).map_err(|error| error.to_string())?;
    db.busy_timeout(std::time::Duration::from_secs(5)).map_err(|error| error.to_string())?;
    Ok(db)
}

pub fn init(paths: &DataPaths) -> Result<(), String> {
    let mut connection = conn(paths)?;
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
        );
        CREATE TABLE IF NOT EXISTS quick_entries (
            id TEXT PRIMARY KEY,
            text TEXT NOT NULL,
            position INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS quick_entries_position ON quick_entries(position);"
    ).map_err(|error| error.to_string())?;
    ensure_columns(&db)?;
    db.execute_batch("CREATE INDEX IF NOT EXISTS records_created_at ON records(created_at); CREATE INDEX IF NOT EXISTS records_is_pinned ON records(is_pinned);").map_err(|error| error.to_string())?;
    rebind_image_resources(&db, paths)?;
    backfill_content_hash(&db)?;
    db.commit().map_err(|error| error.to_string())
}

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

fn rebind_image_resources(db: &Connection, paths: &DataPaths) -> Result<(), String> {
    // 先按托管文件名恢复迁移后的引用，哈希回填与启动清理才能识别当前资源。仅有缩略图时也保留该组引用。
    // Restore references by managed filename before hash backfill and startup cleanup, including groups with only a thumbnail.
    let mut stmt = db.prepare("SELECT id, image_path FROM records WHERE kind = 'image' AND image_path IS NOT NULL").map_err(|error| error.to_string())?;
    let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).map_err(|error| error.to_string())?;
    let mut pending = Vec::new();
    for row in rows {
        let (id, source) = row.map_err(|error| error.to_string())?;
        let source = Path::new(&source);
        let Some(name) = source.file_name().filter(|_| resource_store::owned_name(source)) else { continue; };
        let target = paths.resources.join(name);
        if target == source { continue; }
        let preview = resource_store::preview_path(&target);
        if [&target, &preview].into_iter().any(|path| fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())) {
            pending.push((id, target));
        }
    }
    for (id, target) in pending {
        db.execute("UPDATE records SET image_path = ?1 WHERE id = ?2", params![target.to_string_lossy(), id]).map_err(|error| error.to_string())?;
    }
    Ok(())
}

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
    for duplicate in &duplicates {
        saved.is_pinned |= duplicate.is_pinned;
        if saved.kind == ClipKind::Image && duplicate.image_path.as_ref().is_some_and(|path| std::path::Path::new(path).is_file()) {
            saved.image_path = duplicate.image_path.clone();
        }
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

pub fn import_batch(paths: &DataPaths, items: &[ClipItem]) -> Result<Vec<CaptureSaveOutcome>, String> {
    let mut connection = conn(paths)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|error| error.to_string())?;
    let mut outcomes = Vec::new();
    for item in items {
        let mut incoming = item.clone();
        // 导入的外部 ID 不是覆盖本机记录的授权；同内容合并，不同内容碰撞时分配新身份。
        // An imported ID does not authorize overwriting local content; equal content merges and differing collisions receive a new identity.
        if let Some(existing) = get_on(&tx, &incoming.id)? {
            if existing.kind != incoming.kind || existing.content_hash != incoming.content_hash { incoming.id = uuid::Uuid::new_v4().to_string(); }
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

pub fn list(paths: &DataPaths, query: &str, kind: &str, limit: u32) -> Result<Vec<HistoryRecord>, String> {
    let db = conn(paths)?;
    let pattern = format!("%{}%", query);
    let limit_clause = if limit == 0 { String::new() } else { format!(" LIMIT {}", limit) };

    // 历史上限由设置控制，0 表示无限制；SQL 片段只来自数字设置，避免用户输入影响查询结构。
    // The history limit is settings-driven and 0 means unlimited; the SQL fragment is numeric-only so user input cannot affect query structure.
    let filter = match kind {
        "favorite" => "AND is_pinned = 1",
        "all" => "",
        _ => "AND kind = ?2",
    };
    // 在应用历史上限前匹配完整正文和解码后的路径，避免摘要截断或 JSON 转义漏掉记录。
    // Match full text and decoded paths before applying the history limit so truncation or JSON escaping cannot hide records.
    let sql = format!(
        "SELECT id, kind, summary, text_content, image_path, file_paths, bytes, created_at, content_hash, is_pinned
         FROM records
         WHERE (summary LIKE ?1 OR text_content LIKE ?1 OR EXISTS (
             SELECT 1 FROM json_each(CASE WHEN json_valid(file_paths) THEN file_paths ELSE '[]' END) AS path
             WHERE path.type = 'text' AND path.value LIKE ?1
         )) {filter} ORDER BY created_at DESC{limit_clause}"
    );

    let mut stmt = db.prepare(&sql).map_err(|error| error.to_string())?;
    if kind == "favorite" || kind == "all" {
        let rows = stmt.query_map(params![pattern], row_to_record).map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())
    } else {
        let rows = stmt.query_map(params![pattern, kind], row_to_record).map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())
    }
}

pub fn list_quick_entries(paths: &DataPaths, limit: Option<u32>) -> Result<Vec<QuickEntry>, String> {
    let db = conn(paths)?;
    let mut stmt = db.prepare("SELECT id, text FROM quick_entries ORDER BY position LIMIT ?1").map_err(|error| error.to_string())?;
    let rows = stmt.query_map(params![limit.map(i64::from).unwrap_or(-1)], row_to_quick_entry).map_err(|error| error.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())
}

fn row_to_quick_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<QuickEntry> {
    Ok(QuickEntry { id: row.get(0)?, text: row.get(1)? })
}

pub fn create_quick_entry(paths: &DataPaths, text: &str) -> Result<QuickEntry, String> {
    let mut connection = conn(paths)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|error| error.to_string())?;
    let entry = insert_quick_entry(&tx, text)?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(entry)
}

pub fn create_quick_entry_from_favorite(paths: &DataPaths, record_id: &str) -> Result<QuickEntry, String> {
    let mut connection = conn(paths)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|error| error.to_string())?;
    // 同一事务读取收藏并复制正文，片段从此有独立身份和内容。
    // Read the favorite and copy its body in one transaction so the entry gets its own identity and content.
    let text = get_on(&tx, record_id)?
        .filter(|record| record.kind == ClipKind::Text && record.is_pinned)
        .and_then(|record| record.text_content)
        .ok_or_else(|| "Text favorite not found".to_string())?;
    let entry = insert_quick_entry(&tx, &text)?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(entry)
}

fn insert_quick_entry(db: &Connection, text: &str) -> Result<QuickEntry, String> {
    if text.trim().is_empty() { return Err("Text cannot be empty".into()); }
    let entry = QuickEntry { id: uuid::Uuid::new_v4().to_string(), text: text.to_string() };
    // 前十位属于面板。满十条后新片段从第十一位插入，先移动其后的已有片段。
    // The panel uses the first ten slots. Once full, a new entry goes in slot eleven after existing entries there and below shift down.
    let position: i64 = db.query_row("SELECT min(coalesce(max(position), 0) + 1, 11) FROM quick_entries", [], |row| row.get(0)).map_err(|error| error.to_string())?;
    db.execute("UPDATE quick_entries SET position = position + 1 WHERE position >= ?1", params![position]).map_err(|error| error.to_string())?;
    db.execute("INSERT INTO quick_entries (id, text, position) VALUES (?1, ?2, ?3)", params![entry.id, entry.text, position]).map_err(|error| error.to_string())?;
    Ok(entry)
}

pub fn update_quick_entry(paths: &DataPaths, id: &str, text: &str) -> Result<QuickEntry, String> {
    // 只用 trim 判空，正文原样写入，供面板复制及键入。
    // Trim only to check for blank input and store the original body for panel copy and typing.
    if text.trim().is_empty() { return Err("Text cannot be empty".into()); }
    let db = conn(paths)?;
    db.query_row("UPDATE quick_entries SET text = ?1 WHERE id = ?2 RETURNING id, text", params![text, id], row_to_quick_entry)
        .optional().map_err(|error| error.to_string())?.ok_or_else(|| "Quick entry not found".to_string())
}

pub fn delete_quick_entry(paths: &DataPaths, id: &str) -> Result<(), String> {
    let mut connection = conn(paths)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|error| error.to_string())?;
    let position: i64 = tx.query_row("DELETE FROM quick_entries WHERE id = ?1 RETURNING position", params![id], |row| row.get(0))
        .optional().map_err(|error| error.to_string())?.ok_or_else(|| "Quick entry not found".to_string())?;
    tx.execute("UPDATE quick_entries SET position = position - 1 WHERE position > ?1", params![position]).map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())
}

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
    // 只移动被拖动片段跨过的区间，并在一次事务内提交整个顺序。
    // Shift only the slots crossed by the dragged entry and commit the order in one transaction.
    let shift = if from < to { -1 } else { 1 };
    tx.execute(
        "UPDATE quick_entries SET position = CASE WHEN id = ?1 THEN ?2 ELSE position + ?3 END
         WHERE position BETWEEN ?4 AND ?5",
        params![id, to, shift, from.min(to), from.max(to)],
    ).map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())
}

fn quick_entry_position(db: &Connection, id: &str) -> Result<i64, String> {
    db.query_row("SELECT position FROM quick_entries WHERE id = ?1", params![id], |row| row.get(0))
        .optional().map_err(|error| error.to_string())?.ok_or_else(|| "Quick entry not found".to_string())
}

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
    let records = {
        let mut stmt = tx.prepare("SELECT id, kind, summary, text_content, image_path, file_paths, bytes, created_at, content_hash, is_pinned FROM records").map_err(|error| error.to_string())?;
        let rows = stmt.query_map([], row_to_record).map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?
    };
    let mut deleted = Vec::new();
    for record in records {
        if preserve_pinned && record.is_pinned { continue; }
        if ids.is_some_and(|ids| !ids.contains(&record.id)) { continue; }
        if cutoff.is_some_and(|cutoff| record.created_at.as_str() >= cutoff) { continue; }
        if tx.execute("DELETE FROM records WHERE id = ?1", params![record.id]).map_err(|error| error.to_string())? == 1 { deleted.push(record); }
    }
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
    fn moved_images_and_thumbnail_references_rebind_before_hashing_and_cleanup() {
        let store = TestStore::new();
        let paths = &store.state.paths;
        let path = paths.resources.join(format!("{}.png", uuid::Uuid::new_v4()));
        let missing = paths.resources.join(format!("{}.png", uuid::Uuid::new_v4()));
        let preview = resource_store::preview_path(&missing);
        let legacy = paths.root.join("legacy").join("resources");
        image::RgbaImage::from_pixel(2, 4, image::Rgba([0, 0, 0, 0])).save(&path).unwrap();
        fs::write(&preview, b"thumbnail").unwrap();
        let mut record = text("legacy-image", "unused", true);
        record.kind = ClipKind::Image;
        record.text_content = None;
        record.image_path = Some(legacy.join(path.file_name().unwrap()).to_string_lossy().into_owned());
        record.content_hash = clipboard_service::content_hash_for_bytes("image", &[0; 32]);
        insert_or_refresh(paths, &record).unwrap();
        record.id = "preview-only".into();
        record.image_path = Some(legacy.join(missing.file_name().unwrap()).to_string_lossy().into_owned());
        record.content_hash.clear();
        insert_or_refresh(paths, &record).unwrap();

        init(paths).unwrap();
        init(paths).unwrap();
        resource_store::cleanup_unreferenced(&store.state).unwrap();
        let migrated = get(paths, "legacy-image").unwrap().unwrap();
        assert!(migrated.is_pinned);
        assert_eq!(migrated.image_path.as_deref().map(Path::new), Some(path.as_path()));
        assert_eq!(migrated.content_hash, clipboard_service::content_hash_for_image(2, 4, &[0; 32]));
        let preview_record = get(paths, "preview-only").unwrap().unwrap();
        assert_eq!(preview_record.image_path.as_deref().map(Path::new), Some(missing.as_path()));
        assert!(path.is_file() && preview.is_file());
    }
    #[test]
    fn history_search_matches_body_and_decoded_paths_with_existing_filters() {
        let store = TestStore::new();
        let paths = &store.state.paths;
        let mut long = text("body", &format!("{}body needle", "x".repeat(205)), true);
        long.summary = long.summary.chars().take(200).collect();
        insert_or_refresh(paths, &long).unwrap();
        let mut file = text("file", "1 file", false);
        file.kind = ClipKind::File;
        file.text_content = None;
        file.file_paths = vec![r"C:\Work\project\report.txt".into()];
        file.content_hash = clipboard_service::content_hash_for_paths(&file.file_paths);
        insert_or_refresh(paths, &file).unwrap();

        assert_eq!(list(paths, "body needle", "favorite", 1).unwrap()[0].id, long.id);
        assert_eq!(list(paths, r"C:\Work\project", "file", 1).unwrap()[0].file_paths, file.file_paths);
        assert!(list(paths, r"C:\Work\project", "favorite", 1).unwrap().is_empty());
        assert!(list(paths, "body needle", "file", 1).unwrap().is_empty());
    }
    #[test]
    fn quick_entry_overflow_reordering_and_favorite_copy_preserve_the_original() {
        let store = TestStore::new();
        let paths = &store.state.paths;
        let original = "  \nclipboard text  \n";
        insert_or_refresh(paths, &text("favorite", original, true)).unwrap();
        let first = create_quick_entry(paths, "first").unwrap();
        for _ in 1..10 { create_quick_entry(paths, "repeat").unwrap(); }
        let cloned = create_quick_entry_from_favorite(paths, "favorite").unwrap();
        let newest = create_quick_entry(paths, "newest").unwrap();
        assert_eq!(cloned.text, original);
        assert_eq!(list_quick_entries(paths, None).unwrap()[10].id, newest.id);
        assert_eq!(list_quick_entries(paths, None).unwrap()[11].id, cloned.id);

        update_text_with_merge(paths, "favorite", "changed favorite").unwrap();
        move_quick_entry(paths, &cloned.id, Some(&first.id)).unwrap();
        let panel = list_quick_entries(paths, Some(10)).unwrap();
        assert_eq!(panel.len(), 10);
        assert_eq!(panel[0].id, cloned.id);
        assert_eq!(panel[0].text, original);
        assert_eq!(panel[1].id, first.id);
        update_quick_entry(paths, &cloned.id, " edited \n").unwrap();
        assert_eq!(list_quick_entries(paths, Some(10)).unwrap()[0].text, " edited \n");
        let promoted = list_quick_entries(paths, None).unwrap()[10].id.clone();
        delete_quick_entry(paths, &cloned.id).unwrap();
        assert_eq!(list_quick_entries(paths, Some(10)).unwrap()[9].id, promoted);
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
