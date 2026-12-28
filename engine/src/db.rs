use crate::settings::Limits;
use crate::titles::format_clean_title;
use rusqlite::{params, Connection, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub color: Option<String>,
    pub icon: Option<String>,
    pub is_locked: bool,
    pub item_count: usize,
    pub created_at: String,
    /// Began as a work session: its clips are never deleted by age or number.
    #[serde(default)]
    pub session: bool,
    /// Every copy goes in here at the moment.
    #[serde(default)]
    pub recording: bool,
}

fn generate_pin_salt() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let raw = format!("{}:{}:carbon_salt", nanos, pid);
    let hash = Sha256::digest(raw.as_bytes());
    hex::encode(&hash[0..8])
}

static RECOVERY_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static COLLECTION_ID_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static EXPIRED_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static TRIM_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// ADDENDUM v36 A2: monotonic store version. Bumped exactly once per
/// entry-list mutation (insert / merge-append / dedup-bump / text edit /
/// delete / OCR fill) so windows can compare `store version > cache
/// version` on show and refresh-before-uncloak only when stale.
static STORE_VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn bump_store_version() -> u64 {
    STORE_VERSION.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
}

pub fn store_version() -> u64 {
    STORE_VERSION.load(std::sync::atomic::Ordering::SeqCst)
}

fn generate_recovery_code() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let count = RECOVERY_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let raw = format!("{}:{}:{}:carbon_recovery_seed", nanos, pid, count);
    let hash = Sha256::digest(raw.as_bytes());
    let hex_str = hex::encode(hash).to_uppercase();
    format!("{}-{}-{}-{}", &hex_str[0..4], &hex_str[4..8], &hex_str[8..12], &hex_str[12..16])
}

fn normalize_recovery_code(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_uppercase()
}

fn hash_pin_with_salt(pin: &str, salt: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(b":");
    hasher.update(pin.as_bytes());
    hex::encode(hasher.finalize())
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ClipItem {
    pub id: String,
    pub content_type: String, // 'text', 'code', 'rich_text', 'image', 'file', 'link', 'email', 'color'
    pub title: String,
    pub text_content: Option<String>,
    pub rtf_content: Option<String>,
    pub html_content: Option<String>,
    pub image_path: Option<String>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub file_paths: Option<String>, // JSON array string
    pub is_video: bool,
    pub file_size: u64,
    pub is_pinned: bool,
    pub source_app: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// Decoded payload from a QR code found in an image clip, if one exists.
    pub qr_content: Option<String>,
    #[serde(default)]
    pub is_sensitive: bool,
    #[serde(default)]
    pub expires_at: Option<String>,
    /// Extracted OCR text for image clips, if one exists or has been scanned.
    #[serde(default)]
    pub ocr_text: Option<String>,
    /// What a person called it. `title` stays what Carbon made of the contents.
    #[serde(default)]
    pub name: Option<String>,
}

/// Rows of a table as they were, whatever columns they have.
type Raw = Vec<(String, rusqlite::types::Value)>;
/// What a delete took away, whole: the rows, their places in collections, and the pictures, which wait
/// in a folder of their own. Dropping it makes the delete final.
#[derive(Default)]
pub struct Deleted { rows: Vec<(&'static str, Raw)>, files: Vec<(PathBuf, PathBuf)>, pub ids: Vec<String>, pub at: Option<std::time::Instant> }
impl Deleted { pub fn is_snippet(&self) -> bool { self.rows.first().is_some_and(|r| r.0 == "snippets") } }
impl Drop for Deleted { fn drop(&mut self) { for (_, held) in &self.files { let _ = fs::remove_file(held); } } }

/// A user-authored text-expansion snippet. Lives in its own table and is
/// deliberately untouched by retention / clear-history / duplicate-collapsing
/// logic that only ever operates on captured entries.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Snippet {
    pub id: String,
    pub name: String,
    pub keyword: String,
    pub content: String,
    pub tags: Vec<String>,
    pub icon: Option<String>,
    pub use_count: u64,
    pub last_used_at: Option<String>,
    pub show_confirmation: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct DbStats {
    pub total_items: u64,
    pub db_size_bytes: u64,
    pub text_count: u64,
    pub code_count: u64,
    pub rich_text_count: u64,
    pub image_count: u64,
    pub file_count: u64,
    pub link_count: u64,
    pub email_count: u64,
    pub color_count: u64,
    pub pinned_count: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct BackupEntry {
    pub id: String,
    pub content_type: String,
    pub title: String,
    pub text_content: Option<String>,
    pub rtf_content: Option<String>,
    pub html_content: Option<String>,
    pub image_base64: Option<String>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub file_paths: Option<String>,
    pub is_video: bool,
    pub file_size: u64,
    pub is_pinned: bool,
    pub source_app: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub qr_content: Option<String>,
    pub ocr_text: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct BackupCollection {
    pub id: String,
    pub name: String,
    pub color: Option<String>,
    pub icon: Option<String>,
    pub created_at: String,
    #[serde(default)]
    pub clip_ids: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct BackupPayload {
    pub version: u32,
    pub app: String,
    pub exported_at: String,
    pub total_items: usize,
    pub entries: Vec<BackupEntry>,
    /// Snippets are part of the backup, but the system-wide expansion
    /// enabled flag is deliberately never stored here (see settings.rs).
    /// Restoring a backup must never silently re-enable keystroke monitoring.
    #[serde(default)]
    pub snippets: Vec<Snippet>,
    /// Unlocked collections and their clip memberships. Locked (PIN-protected)
    /// collections and their items are intentionally excluded from plain JSON exports.
    #[serde(default)]
    pub collections: Vec<BackupCollection>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ImportResult {
    pub imported_count: usize,
    pub total_in_file: usize,
}

/// Where pictures of deleted clips wait, inside the folder they were in.
const HELD: &str = "deleted";
/// Every type of clip there is.
pub const KINDS: [&str; 8] = ["text", "code", "rich_text", "image", "file", "link", "email", "color"];
/// Whether a text has these words as lines of their own.
fn holds(old: &str, new: &str) -> bool {
    new.is_empty() || old.match_indices(new).any(|(start, _)| {
        let end = start + new.len();
        (start == 0 || old.as_bytes()[start - 1] == b'\n') && (end == old.len() || matches!(old.as_bytes()[end], b'\n' | b'\r'))
    })
}
/// The copies a clip was joined from, by the lengths kept with it. `None` when it wasn't, or its words have changed since.
fn copies<'a>(text: &'a str, lens: Option<&str>) -> Option<Vec<&'a str>> {
    let lens: Vec<usize> = lens?.split(',').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    let (mut out, mut at) = (vec![], 0usize);
    for (n, len) in lens.iter().enumerate() {
        if n > 0 { if text.as_bytes().get(at) != Some(&b'\n') { return None } at += 1 }
        let end = at.checked_add(*len)?;
        out.push(text.get(at..end)?);
        at = end;
    }
    (out.len() > 1 && at == text.len()).then_some(out)
}
/// The lengths to keep once `new` was added to `old`.
fn lens_with(old: &str, lens: Option<&str>, new: &str) -> Option<String> {
    if old.is_empty() { return None }
    let mut v = copies(old, lens).map_or_else(|| vec![old.len()], |c| c.iter().map(|x| x.len()).collect());
    v.push(new.len());
    Some(v.iter().map(usize::to_string).collect::<Vec<_>>().join(","))
}
fn raw_rows(conn: &Connection, table: &str, key: &str, id: &str) -> Result<Vec<Raw>, String> {
    let mut q = conn.prepare(&format!("SELECT * FROM {table} WHERE {key} = ?1")).map_err(|e| e.to_string())?;
    let names: Vec<String> = q.column_names().into_iter().map(str::to_owned).collect();
    let rows = q.query_map([id], |r| names.iter().enumerate().map(|(n, c)| Ok((c.clone(), r.get::<_, rusqlite::types::Value>(n)?))).collect::<Result<Raw, _>>()).map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

pub struct DbState {
    pub conn: Mutex<Connection>,
    pub db_path: PathBuf,
}

/// Word/prefix search uses the Unicode FTS5 index (covering title, text,
/// file paths, extracted OCR text, and decoded QR payloads). Literal terms
/// also match code identifiers and URLs; LIKE metacharacters remain literal.
/// Collection, pin and type constraints apply to every match.
fn append_content_search(
    query: &mut String,
    params: &mut Vec<Box<dyn rusqlite::ToSql>>,
    search: Option<&str>,
) {
    let terms: Vec<&str> = search.unwrap_or("").split_whitespace().collect();
    if terms.is_empty() {
        return;
    }
    // Keep words on FTS. Punctuation uses indexed candidates before a literal
    // check; OR-ing LIKE here scanned every stored document on every key.
    let indexed: Vec<String> = terms.iter()
        .filter(|term| term.chars().any(char::is_alphanumeric))
        .map(|term| format!("\"{}\"*", term.replace('"', "\"\"")))
        .collect();
    if !indexed.is_empty() {
        query.push_str(" AND id IN (SELECT id FROM entries_fts WHERE entries_fts MATCH ?)");
        params.push(Box::new(indexed.join(" AND ")));
    }
    for term in terms.iter().filter(|term| !term.chars().all(char::is_alphanumeric)) {
        query.push_str(
            " AND ((content_type <> 'image' AND (title LIKE ? ESCAPE '\\' OR text_content LIKE ? ESCAPE '\\')) \
             OR file_paths LIKE ? ESCAPE '\\' \
             OR ocr_text LIKE ? ESCAPE '\\' \
             OR qr_content LIKE ? ESCAPE '\\')"
        );
        let escaped = term.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
        let pattern = format!("%{}%", escaped);
        for _ in 0..5 {
            params.push(Box::new(pattern.clone()));
        }
    }
}

/// Goes up when the rules for what counts as formatted text change.
const RICH_RULES: i64 = 1;

impl DbState {
    pub fn new(db_path: PathBuf) -> Result<Self, String> {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }

        let conn = Connection::open(&db_path).map_err(|e| e.to_string())?;
        // A history from Carbon 0.1 is copied once before anything in it changes. Without the copy it stays as it is.
        let older = conn.query_row("SELECT (SELECT count(*) FROM pragma_table_info('entries')) > 0 AND (SELECT count(*) FROM pragma_table_info('entries') WHERE name = 'remind_at') = 0", [], |r| r.get::<_, bool>(0)).map_err(|e| e.to_string())?;
        let copy = db_path.with_file_name("carbon_history before 0.2.db");
        if older && !copy.exists() { conn.execute("VACUUM INTO ?1", params![copy.to_string_lossy()]).map_err(|e| format!("The old history couldn’t be copied first, so it wasn’t opened: {e}"))?; }

        // Enable WAL mode for performance & concurrent reads
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| e.to_string())?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|e| e.to_string())?;

        let state = DbState {
            conn: Mutex::new(conn),
            db_path,
        };

        state.init_tables()?;
        // Older histories may predate the FTS triggers. Backfill missing rows
        // using the integer rowid index instead of scanning the unindexed `id` column.
        {
            let conn = state.conn.lock().map_err(|e| e.to_string())?;
            conn.execute(
                "INSERT INTO entries_fts(rowid, id, title, text_content, file_paths, ocr_text, qr_content)
                 SELECT rowid, id,
                        CASE WHEN content_type = 'image' THEN '' ELSE title END,
                        CASE WHEN content_type = 'image' THEN '' ELSE COALESCE(text_content, '') END,
                        COALESCE(file_paths, ''),
                        COALESCE(ocr_text, ''),
                        COALESCE(qr_content, '')
                 FROM entries WHERE NOT EXISTS (SELECT 1 FROM entries_fts WHERE rowid = entries.rowid)",
                [],
            ).map_err(|e| e.to_string())?;
        }
        state.refresh_titles()?;
        Ok(state)
    }

    fn init_tables(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS entries (
                id TEXT PRIMARY KEY,
                content_type TEXT NOT NULL,
                title TEXT NOT NULL,
                text_content TEXT,
                rtf_content TEXT,
                html_content TEXT,
                image_path TEXT,
                image_width INTEGER,
                image_height INTEGER,
                file_paths TEXT,
                is_video INTEGER DEFAULT 0,
                file_size INTEGER NOT NULL,
                is_pinned INTEGER DEFAULT 0,
                source_app TEXT,
                created_at TEXT DEFAULT (datetime('now', 'localtime')),
                updated_at TEXT DEFAULT (datetime('now', 'localtime')),
                qr_content TEXT,
                is_sensitive INTEGER DEFAULT 0,
                expires_at TEXT,
                ocr_text TEXT
            );",
            [],
        )
        .map_err(|e| e.to_string())?;

        // Add fields introduced after the first public database schema.
        let mut columns = conn
            .prepare("PRAGMA table_info(entries)")
            .map_err(|e| e.to_string())?;
        let col_names: Vec<String> = columns
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();

        if !col_names.contains(&"qr_content".to_string()) {
            conn.execute("ALTER TABLE entries ADD COLUMN qr_content TEXT", [])
                .map_err(|e| e.to_string())?;
        }
        if !col_names.contains(&"is_sensitive".to_string()) {
            conn.execute("ALTER TABLE entries ADD COLUMN is_sensitive INTEGER DEFAULT 0", [])
                .map_err(|e| e.to_string())?;
        }
        if !col_names.contains(&"expires_at".to_string()) {
            conn.execute("ALTER TABLE entries ADD COLUMN expires_at TEXT", [])
                .map_err(|e| e.to_string())?;
        }
        if !col_names.contains(&"ocr_text".to_string()) {
            conn.execute("ALTER TABLE entries ADD COLUMN ocr_text TEXT", [])
                .map_err(|e| e.to_string())?;
        }
        if !col_names.contains(&"ocr_engine".to_string()) {
            conn.execute("ALTER TABLE entries ADD COLUMN ocr_engine TEXT", []).map_err(|e| e.to_string())?;
        }
        if !col_names.contains(&"source_url".to_string()) {
            conn.execute("ALTER TABLE entries ADD COLUMN source_url TEXT", []).map_err(|e| e.to_string())?;
        }
        if !col_names.contains(&"name".to_string()) {
            conn.execute("ALTER TABLE entries ADD COLUMN name TEXT", []).map_err(|e| e.to_string())?;
        }
        // When it should come back, whether that was said, and the table read from a picture (empty: there is none).
        // merged_lens: how long each copy is, in bytes, of those that were joined into this clip.
        for (name, kind) in [("remind_at", "TEXT"), ("remind_rang", "INTEGER NOT NULL DEFAULT 0"), ("table_json", "TEXT"), ("source_spot", "TEXT"), ("merged_lens", "TEXT")] {
            if !col_names.iter().any(|c| c == name) { conn.execute(&format!("ALTER TABLE entries ADD COLUMN {name} {kind}"), []).map_err(|e| e.to_string())?; }
        }


        // FTS5 Table for fast search (includes OCR text & decoded QR payloads)
        let fts_sql: String = conn.query_row(
            "SELECT COALESCE((SELECT sql FROM sqlite_master WHERE type='table' AND name='entries_fts'), '')",
            [], |row| row.get(0),
        ).map_err(|e| e.to_string())?;
        let fts_needs_schema_upgrade = !fts_sql.is_empty() && (!fts_sql.contains("ocr_text") || !fts_sql.contains("qr_content"));
        if fts_needs_schema_upgrade {
            conn.execute_batch(
                "DROP TRIGGER IF EXISTS entries_ai;
                 DROP TRIGGER IF EXISTS entries_ad;
                 DROP TRIGGER IF EXISTS entries_au;
                 DROP TABLE IF EXISTS entries_fts;"
            ).map_err(|e| e.to_string())?;
        }

        conn.execute(
            "CREATE VIRTUAL TABLE IF NOT EXISTS entries_fts USING fts5(
                id UNINDEXED,
                title,
                text_content,
                file_paths,
                ocr_text,
                qr_content,
                tokenize='unicode61'
            );",
            [],
        )
        .map_err(|e| e.to_string())?;

        // FTS id is UNINDEXED. Deleting by id scanned all stored documents
        // on every bump/edit. Align FTS rowids with entries and address the
        // index by its native integer key. Migrate only the derived index,
        // atomically; every stored capture and collection stays untouched.
        let trigger_sql: String = conn.query_row(
            "SELECT COALESCE((SELECT sql FROM sqlite_master WHERE type='trigger' AND name='entries_ai'), '')",
            [], |row| row.get(0),
        ).map_err(|e| e.to_string())?;
        if fts_needs_schema_upgrade || !trigger_sql.contains("new.rowid") || !trigger_sql.contains("ocr_text") {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 DROP TRIGGER IF EXISTS entries_ai;
                 DROP TRIGGER IF EXISTS entries_ad;
                 DROP TRIGGER IF EXISTS entries_au;
                 DELETE FROM entries_fts;
                 INSERT INTO entries_fts(rowid, id, title, text_content, file_paths, ocr_text, qr_content)
                 SELECT rowid, id,
                        CASE WHEN content_type = 'image' THEN '' ELSE title END,
                        CASE WHEN content_type = 'image' THEN '' ELSE COALESCE(text_content, '') END,
                        COALESCE(file_paths, ''),
                        COALESCE(ocr_text, ''),
                        COALESCE(qr_content, '')
                 FROM entries;
                 CREATE TRIGGER entries_ai AFTER INSERT ON entries BEGIN
                    INSERT INTO entries_fts(rowid, id, title, text_content, file_paths, ocr_text, qr_content)
                    VALUES (
                        new.rowid,
                        new.id,
                        CASE WHEN new.content_type = 'image' THEN '' ELSE new.title END,
                        CASE WHEN new.content_type = 'image' THEN '' ELSE COALESCE(new.text_content, '') END,
                        COALESCE(new.file_paths, ''),
                        COALESCE(new.ocr_text, ''),
                        COALESCE(new.qr_content, '')
                    );
                 END;
                 CREATE TRIGGER entries_ad AFTER DELETE ON entries BEGIN
                    DELETE FROM entries_fts WHERE rowid = old.rowid;
                 END;
                 CREATE TRIGGER entries_au AFTER UPDATE ON entries
                 WHEN old.title IS NOT new.title OR old.text_content IS NOT new.text_content
                      OR old.file_paths IS NOT new.file_paths OR old.ocr_text IS NOT new.ocr_text
                      OR old.qr_content IS NOT new.qr_content OR old.content_type IS NOT new.content_type
                      OR old.rowid IS NOT new.rowid BEGIN
                    DELETE FROM entries_fts WHERE rowid = old.rowid;
                    INSERT INTO entries_fts(rowid, id, title, text_content, file_paths, ocr_text, qr_content)
                    VALUES (
                        new.rowid,
                        new.id,
                        CASE WHEN new.content_type = 'image' THEN '' ELSE new.title END,
                        CASE WHEN new.content_type = 'image' THEN '' ELSE COALESCE(new.text_content, '') END,
                        COALESCE(new.file_paths, ''),
                        COALESCE(new.ocr_text, ''),
                        COALESCE(new.qr_content, '')
                    );
                 END;
                 COMMIT;"
            ).map_err(|e| e.to_string())?;
        }

        // Collections table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS collections (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                color TEXT,
                icon TEXT,
                pin_hash TEXT,
                pin_salt TEXT,
                recovery_hash TEXT,
                recovery_salt TEXT,
                created_at TEXT DEFAULT (datetime('now', 'localtime'))
            );",
            [],
        )
        .map_err(|e| e.to_string())?;

        let mut col_columns = conn
            .prepare("PRAGMA table_info(collections)")
            .map_err(|e| e.to_string())?;
        let col_col_names: Vec<String> = col_columns
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();

        if !col_col_names.contains(&"recovery_hash".to_string()) {
            conn.execute("ALTER TABLE collections ADD COLUMN recovery_hash TEXT", [])
                .map_err(|e| e.to_string())?;
        }
        if !col_col_names.contains(&"recovery_salt".to_string()) {
            conn.execute("ALTER TABLE collections ADD COLUMN recovery_salt TEXT", [])
                .map_err(|e| e.to_string())?;
        }

        for (name, kind) in [("session", "INTEGER NOT NULL DEFAULT 0"), ("recording", "INTEGER NOT NULL DEFAULT 0")] {
            if !col_col_names.iter().any(|c| c == name) { conn.execute(&format!("ALTER TABLE collections ADD COLUMN {name} {kind}"), []).map_err(|e| e.to_string())?; }
        }
        // Where a clip was pasted. Only the app and the time, never what was around it.
        conn.execute_batch("CREATE TABLE IF NOT EXISTS clip_pastes (clip_id TEXT NOT NULL, app TEXT NOT NULL, at TEXT NOT NULL);
            CREATE INDEX IF NOT EXISTS clip_pastes_clip ON clip_pastes(clip_id, at);").map_err(|e| e.to_string())?;
        // Clip-Collection Association Table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS clip_collections (
                clip_id TEXT NOT NULL,
                collection_id TEXT NOT NULL,
                added_at TEXT DEFAULT (datetime('now', 'localtime')),
                PRIMARY KEY (clip_id, collection_id),
                FOREIGN KEY (clip_id) REFERENCES entries(id) ON DELETE CASCADE,
                FOREIGN KEY (collection_id) REFERENCES collections(id) ON DELETE CASCADE
            );",
            [],
        )
        .map_err(|e| e.to_string())?;

        // Snippets table — user-authored content, fully separate from captured
        // entries so retention/clear-history/duplicate-collapsing never touch it.
        conn.execute(
            "CREATE TABLE IF NOT EXISTS snippets (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                keyword TEXT NOT NULL,
                content TEXT NOT NULL,
                tags TEXT DEFAULT '[]',
                icon TEXT,
                use_count INTEGER DEFAULT 0,
                last_used_at TEXT,
                show_confirmation INTEGER DEFAULT 1,
                created_at TEXT DEFAULT (datetime('now', 'localtime')),
                updated_at TEXT DEFAULT (datetime('now', 'localtime'))
            );",
            [],
        )
        .map_err(|e| e.to_string())?;

        // Defensive migration for dbs that may predate a column (all current
        // columns, so the full table is always well-formed).
        let mut sn_columns = conn
            .prepare("PRAGMA table_info(snippets)")
            .map_err(|e| e.to_string())?;
        let sn_col_names: Vec<String> = sn_columns
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        for (col, decl) in [
            ("tags", "TEXT DEFAULT '[]'"),
            ("icon", "TEXT"),
            ("use_count", "INTEGER DEFAULT 0"),
            ("last_used_at", "TEXT"),
            ("show_confirmation", "INTEGER DEFAULT 0"),
        ] {
            if !sn_col_names.contains(&col.to_string()) {
                conn.execute(
                    &format!("ALTER TABLE snippets ADD COLUMN {} {}", col, decl),
                    [],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        conn.execute("CREATE INDEX IF NOT EXISTS idx_snippets_name ON snippets(name)", []).ok();
        conn.execute("CREATE INDEX IF NOT EXISTS idx_snippets_keyword ON snippets(keyword)", []).ok();

        // Seed default starter snippets if table is fresh/empty
        let sn_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM snippets", [], |row| row.get(0))
            .unwrap_or(0);
        if sn_count == 0 {
            let _ = conn.execute(
                "INSERT INTO snippets (id, name, keyword, content, tags, icon, show_confirmation) VALUES
                ('snip_select', 'Quote Selection', '/select', '> {selection}', '[\"quote\"]', '💬', 1),
                ('snip_note', 'Meeting Note', '/note', 'Date: {date format=\"YYYY-MM-DD\"}\nTo: {argument name=\"who\" default=\"Team\"}\n\nNotes:\n- {cursor}', '[\"work\"]', '📝', 1),
                ('snip_date', 'Current Date', '/date', '{date format=\"YYYY-MM-DD\"}', '[\"util\"]', '📅', 1),
                ('snip_inner', 'Greeting', '/inner', 'Hello {argument name=\"name\" default=\"there\"}!', '[\"greeting\"]', '👋', 1);",
                [],
            );
        }

        // Fast query indexes for instant sidebar tab loading
        conn.execute("CREATE INDEX IF NOT EXISTS idx_entries_created_at ON entries(created_at DESC)", []).ok();
        conn.execute("CREATE INDEX IF NOT EXISTS idx_entries_content_type ON entries(content_type)", []).ok();
        conn.execute("CREATE INDEX IF NOT EXISTS idx_entries_is_pinned ON entries(is_pinned)", []).ok();
        conn.execute("CREATE INDEX IF NOT EXISTS idx_entries_expires_at ON entries(expires_at)", []).ok();
        conn.execute("CREATE INDEX IF NOT EXISTS idx_clip_collections_col ON clip_collections(collection_id)", []).ok();
        conn.execute("CREATE INDEX IF NOT EXISTS idx_clip_collections_clip ON clip_collections(clip_id)", []).ok();

        Ok(())
    }

    /// One-time cleanup for entries captured before title formatting existed:
    /// rewrites verbose/raw titles (long multi-line dumps, 60+ char strings)
    /// with the same clean single-line format used for new captures.
    /// Images and files keep their concise native titles.
    pub fn refresh_titles(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        // Reading formatted copies is slow, so what each of them is gets decided once with these rules.
        let rich_known = conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap_or(0) >= RICH_RULES;
        let sql = if rich_known {
            "SELECT id, content_type, title, text_content,
                    NULL, NULL, source_app,
                    ((html_content IS NOT NULL AND TRIM(html_content) <> '') OR (rtf_content IS NOT NULL AND TRIM(rtf_content) <> ''))
             FROM entries"
        } else {
            "SELECT id, content_type, title, text_content, html_content, rtf_content, source_app, 0 FROM entries"
        };
        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, i32>(7)? != 0,
                ))
            })
            .map_err(|e| e.to_string())?;

        let mut to_update: Vec<(String, String, String)> = Vec::new(); // (id, clean_title, content_type)
        for r in rows {
            let (id, content_type, title, text_content, html_content, rtf_content, source_app, has_fmt) =
                r.map_err(|e| e.to_string())?;

            if content_type == "image" && (title.contains(" × ") || title.starts_with("PNG image")) {
                if title != "Image" {
                    to_update.push((id, "Image".to_string(), content_type));
                }
            } else if content_type == "file" && title.contains(" files (") {
                if let Some(idx) = title.find(" files (") {
                    let clean = format!("{} files", &title[..idx]);
                    if clean != title {
                        to_update.push((id, clean, content_type));
                    }
                }
            } else {
                let is_text_based = matches!(
                    content_type.as_str(),
                    "text" | "code" | "rich_text" | "link" | "email" | "color"
                );
                if is_text_based {
                    let source = text_content.as_deref().unwrap_or(&title);
                    let formatted = if rich_known { has_fmt } else { [&html_content, &rtf_content].into_iter().flatten().any(|x| !x.trim().is_empty()) };
                    let detected_type = if formatted && rich_known { content_type.clone() } else { crate::watcher::classify_text_content(
                        source,
                        html_content.as_deref(),
                        rtf_content.as_deref(),
                        source_app.as_deref(),
                    ) };

                    // A legacy classification repair must never delete a
                    // capture (including pinned and collected captures).
                    // Re-sort all text-based categories using the hardened
                    // classifier so legacy false positives (e.g. "Please do so"
                    // or "=== VERSIONS ===" stuck in `code`, or `package.json`
                    // stuck in `link`) move cleanly into their true category.
                    let target_type = if content_type == "code" && detected_type != "code" {
                        detected_type
                    } else if content_type == "link" && detected_type != "link" {
                        detected_type
                    } else if content_type == "rich_text" && detected_type != "rich_text" {
                        detected_type
                    } else if content_type == "text"
                        && matches!(
                            detected_type.as_str(),
                            "code" | "link" | "email" | "color" | "file"
                        )
                    {
                        detected_type
                    } else {
                        content_type.clone()
                    };

                    let clean = format_clean_title(source, &target_type);
                    if clean != title || target_type != content_type {
                        to_update.push((id, clean, target_type));
                    }
                }
            }
        }
        drop(stmt);

        if !to_update.is_empty() {
            conn.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
            let mut upd = conn.prepare("UPDATE entries SET title = ?1, content_type = ?2 WHERE id = ?3").map_err(|e| e.to_string())?;
            for (id, clean, new_type) in to_update {
                // The entries_au trigger keeps the FTS index in sync automatically.
                if let Err(e) = upd.execute(params![clean, new_type, id]) {
                    drop(upd);
                    let _ = conn.execute_batch("ROLLBACK");
                    return Err(e.to_string());
                }
            }
            drop(upd);
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
        }
        if !rich_known { conn.pragma_update(None, "user_version", RICH_RULES).map_err(|e| e.to_string())?; }

        Ok(())
    }

    /// One-time idempotent repair for historical Glint screenshot entries that
    /// were previously captured as `file` clips (pointing at
    /// `...\com.glint.app\attachments\glint-*.png`). Converts any single-image
    /// Glint attachment still present on disk into a first-class `image` clip
    /// while preserving original `id`, timestamps, pins, and collections.
    /// Regular Windows Explorer file copies are never touched.
    pub fn repair_glint_image_entries(
        &self,
        media_dir: &std::path::Path,
        image_size_limit_mb: u32,
    ) -> Result<usize, String> {
        let candidates: Vec<(String, String, Option<String>)> = {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            let mut stmt = conn
                .prepare(
                    "SELECT id, file_paths, source_app FROM entries
                     WHERE content_type = 'file'
                       AND file_paths IS NOT NULL
                       AND LOWER(file_paths) LIKE '%com.glint.app%'",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            rows.filter_map(|r| r.ok()).collect()
        };

        if candidates.is_empty() {
            return Ok(0);
        }

        let mut converted = 0usize;
        for (entry_id, file_paths_json, source_app) in candidates {
            let paths: Vec<String> = match serde_json::from_str(&file_paths_json) {
                Ok(p) => p,
                Err(_) => continue,
            };
            if paths.len() != 1 {
                continue;
            }
            let src_path = std::path::Path::new(&paths[0]);
            if !crate::watcher::is_image_file_ext(src_path) || !src_path.is_file() {
                continue;
            }
            if let Some(captured) = crate::watcher::capture_image_from_file(
                src_path,
                media_dir,
                image_size_limit_mb,
                source_app,
                false,
            ) {
                let conn = self.conn.lock().map_err(|e| e.to_string())?;
                conn.execute(
                    "UPDATE entries
                     SET content_type = 'image',
                         title = 'Image',
                         text_content = NULL,
                         file_paths = NULL,
                         is_video = 0,
                         image_path = ?1,
                         image_width = ?2,
                         image_height = ?3,
                         file_size = ?4,
                         qr_content = ?5
                     WHERE id = ?6",
                    params![
                        captured.image_path,
                        captured.image_width,
                        captured.image_height,
                        captured.file_size,
                        captured.qr_content,
                        entry_id,
                    ],
                )
                .map_err(|e| e.to_string())?;
                converted += 1;
            }
        }

        Ok(converted)
    }

    pub fn cleanup_expired_entries(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        // 1. Securely overwrite expired sensitive entries
        conn.execute(
            "UPDATE entries
             SET title = '••••••••', text_content = '••••••••', rtf_content = NULL, html_content = NULL, qr_content = NULL, name = NULL
             WHERE expires_at IS NOT NULL AND expires_at <= datetime('now', 'localtime')",
            [],
        )
        .map_err(|e| e.to_string())?;

        // 2. Delete expired entries
        let n = conn.execute(
            "DELETE FROM entries
             WHERE expires_at IS NOT NULL AND expires_at <= datetime('now', 'localtime')",
            [],
        )
        .map_err(|e| e.to_string())?;
        if n > 0 { EXPIRED_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }

        Ok(())
    }

    pub fn insert_entry(&self, item: &mut ClipItem) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        // Stamp the item itself so event payloads emitted after insert carry
        // real timestamps (frontends group by created_at). To the millisecond, or two copies within
        // a second would have no order.
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string();
        item.created_at = now.clone();
        item.updated_at = now;

        conn.execute(
            "INSERT INTO entries (
                id, content_type, title, text_content, rtf_content, html_content,
                image_path, image_width, image_height, file_paths, is_video, file_size,
                is_pinned, source_app, created_at, updated_at, qr_content, is_sensitive, expires_at, ocr_text, name
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)",
            params![
                item.id,
                item.content_type,
                item.title,
                item.text_content,
                item.rtf_content,
                item.html_content,
                item.image_path,
                item.image_width,
                item.image_height,
                item.file_paths,
                if item.is_video { 1 } else { 0 },
                item.file_size as i64,
                if item.is_pinned { 1 } else { 0 },
                item.source_app,
                item.created_at,
                item.updated_at,
                item.qr_content,
                if item.is_sensitive { 1 } else { 0 },
                item.expires_at,
                item.ocr_text,
                item.name,
            ],
        )
        .map_err(|e| e.to_string())?;

        bump_store_version();
        Ok(())
    }

    pub fn get_today_entries(
        &self,
        search: Option<&str>,
        category: Option<&str>,
        collection_id: Option<&str>,
    ) -> Result<Vec<ClipItem>, String> {
        let _ = self.cleanup_expired_entries();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        let mut query = String::from(
            "SELECT id, content_type, title, text_content, rtf_content, html_content,
                    image_path, image_width, image_height, file_paths, is_video, file_size,
                    is_pinned, source_app, created_at, updated_at, qr_content, is_sensitive, expires_at, ocr_text, name
             FROM entries
             WHERE date(created_at) = date('now', 'localtime')"
        );

        let mut params_vec: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

        if let Some(col_id) = collection_id {
            if !col_id.trim().is_empty() {
                query.push_str(" AND id IN (SELECT clip_id FROM clip_collections WHERE collection_id = ?)");
                params_vec.push(Box::new(col_id.to_string()));
            }
        } else {
            // Main screen (no collection filter) — hide items that are in any locked collection
            query.push_str(
                " AND id NOT IN (SELECT clip_id FROM clip_collections JOIN collections ON collections.id = clip_collections.collection_id WHERE collections.pin_hash IS NOT NULL)"
            );
        }

        if let Some(cat) = category {
            if !cat.is_empty() && cat != "all" {
                query.push_str(" AND content_type = ?");
                params_vec.push(Box::new(cat.to_string()));
            }
        }

        if collection_id.filter(|id| !id.trim().is_empty()).is_none()
            && search.map_or(false, |q| !q.trim().is_empty()) {
            query.push_str(" AND id NOT IN (SELECT clip_id FROM clip_collections)");
        }
        append_content_search(&mut query, &mut params_vec, search);

        query.push_str(" ORDER BY created_at DESC");

        let mut stmt = conn.prepare(&query).map_err(|e| e.to_string())?;
        let params_slice: Vec<&dyn rusqlite::ToSql> = params_vec.iter().map(|p| p.as_ref()).collect();

        let rows = stmt
            .query_map(params_slice.as_slice(), |row| {
                Ok(ClipItem {
                    id: row.get(0)?,
                    content_type: row.get(1)?,
                    title: row.get(2)?,
                    text_content: row.get(3)?,
                    rtf_content: row.get(4)?,
                    html_content: row.get(5)?,
                    image_path: row.get(6)?,
                    image_width: row.get(7)?,
                    image_height: row.get(8)?,
                    file_paths: row.get(9)?,
                    is_video: row.get::<_, i32>(10)? == 1,
                    file_size: row.get::<_, i64>(11)? as u64,
                    is_pinned: row.get::<_, i32>(12)? == 1,
                    source_app: row.get(13)?,
                    created_at: row.get(14)?,
                    updated_at: row.get(15)?,
                    qr_content: row.get(16)?,
                    is_sensitive: row.get::<_, i32>(17)? == 1,
                    expires_at: row.get(18)?,
                    ocr_text: row.get(19)?,
                    name: row.get(20)?,
                })
            })
            .map_err(|e| e.to_string())?;

        let mut items = Vec::new();
        for r in rows {
            items.push(r.map_err(|e| e.to_string())?);
        }
        Ok(items)
    }

    pub fn get_all_entries(
        &self,
        search: Option<&str>,
        category: Option<&str>,
        pinned_only: bool,
        collection_id: Option<&str>,
    ) -> Result<Vec<ClipItem>, String> {
        self.get_all_entries_limited(search, category, pinned_only, collection_id, None)
    }

    pub fn get_all_entries_limited(
        &self, search: Option<&str>, category: Option<&str>, pinned_only: bool,
        collection_id: Option<&str>, limit: Option<usize>,
    ) -> Result<Vec<ClipItem>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        let mut query = String::from(
            "SELECT id, content_type, title, text_content, rtf_content, html_content,
                    image_path, image_width, image_height, file_paths, is_video, file_size,
                    is_pinned, source_app, created_at, updated_at, qr_content, is_sensitive, expires_at, ocr_text, name
             FROM entries WHERE 1=1"
        );

        let mut params_vec: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

        if let Some(col_id) = collection_id {
            if !col_id.trim().is_empty() {
                query.push_str(" AND id IN (SELECT clip_id FROM clip_collections WHERE collection_id = ?)");
                params_vec.push(Box::new(col_id.to_string()));
            }
        } else {
            // Main screen (no collection filter) — hide items that are in any locked collection
            query.push_str(
                " AND id NOT IN (SELECT clip_id FROM clip_collections JOIN collections ON collections.id = clip_collections.collection_id WHERE collections.pin_hash IS NOT NULL)"
            );
        }

        if pinned_only {
            query.push_str(" AND is_pinned = 1");
        }

        if let Some(cat) = category {
            if !cat.is_empty() && cat != "all" {
                query.push_str(" AND content_type = ?");
                params_vec.push(Box::new(cat.to_string()));
            }
        }

        if collection_id.filter(|id| !id.trim().is_empty()).is_none()
            && search.map_or(false, |q| !q.trim().is_empty()) {
            query.push_str(" AND id NOT IN (SELECT clip_id FROM clip_collections)");
        }
        append_content_search(&mut query, &mut params_vec, search);

        query.push_str(" ORDER BY created_at DESC");
        if let Some(limit) = limit {
            query.push_str(" LIMIT ?");
            params_vec.push(Box::new(limit as i64));
        }


        let mut stmt = conn.prepare(&query).map_err(|e| e.to_string())?;
        let params_slice: Vec<&dyn rusqlite::ToSql> = params_vec.iter().map(|p| p.as_ref()).collect();

        let rows = stmt
            .query_map(params_slice.as_slice(), |row| {
                Ok(ClipItem {
                    id: row.get(0)?,
                    content_type: row.get(1)?,
                    title: row.get(2)?,
                    text_content: row.get(3)?,
                    rtf_content: row.get(4)?,
                    html_content: row.get(5)?,
                    image_path: row.get(6)?,
                    image_width: row.get(7)?,
                    image_height: row.get(8)?,
                    file_paths: row.get(9)?,
                    is_video: row.get::<_, i32>(10)? == 1,
                    file_size: row.get::<_, i64>(11)? as u64,
                    is_pinned: row.get::<_, i32>(12)? == 1,
                    source_app: row.get(13)?,
                    created_at: row.get(14)?,
                    updated_at: row.get(15)?,
                    qr_content: row.get(16)?,
                    is_sensitive: row.get::<_, i32>(17)? == 1,
                    expires_at: row.get(18)?,
                    ocr_text: row.get(19)?,
                    name: row.get(20)?,
                })
            })
            .map_err(|e| e.to_string())?;

        let mut items = Vec::new();
        for r in rows {
            items.push(r.map_err(|e| e.to_string())?);
        }
        Ok(items)
    }

    /// Fast path for the quick overlay: most recent N entries, no filters.
    /// Omits `rtf_content` (unused in list views) and non-rich `html_content` to cut I/O and memory.
    pub fn get_overlay_entries(&self, limit: usize) -> Result<Vec<ClipItem>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let lim = (limit as i64).clamp(50, 1000);
        let mut stmt = conn
            .prepare(
                "SELECT id, content_type, title, text_content,
                        CASE WHEN content_type = 'rich_text' AND is_sensitive = 0 THEN html_content ELSE NULL END,
                        image_path, image_width, image_height, file_paths, is_video, file_size,
                        is_pinned, source_app, created_at, updated_at, qr_content, is_sensitive, expires_at, ocr_text, name
                 FROM entries WHERE id NOT IN (SELECT clip_id FROM clip_collections JOIN collections ON collections.id = clip_collections.collection_id WHERE collections.pin_hash IS NOT NULL) ORDER BY created_at DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![lim], |row| {
                Ok(ClipItem {
                    id: row.get(0)?,
                    content_type: row.get(1)?,
                    title: row.get(2)?,
                    text_content: row.get(3)?,
                    rtf_content: None,
                    html_content: row.get(4)?,
                    image_path: row.get(5)?,
                    image_width: row.get(6)?,
                    image_height: row.get(7)?,
                    file_paths: row.get(8)?,
                    is_video: row.get::<_, i32>(9)? == 1,
                    file_size: row.get::<_, i64>(10)? as u64,
                    is_pinned: row.get::<_, i32>(11)? == 1,
                    source_app: row.get(12)?,
                    created_at: row.get(13)?,
                    updated_at: row.get(14)?,
                    qr_content: row.get(15)?,
                    is_sensitive: row.get::<_, i32>(16)? == 1,
                    expires_at: row.get(17)?,
                    ocr_text: row.get(18)?,
                    name: row.get(19)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut items = Vec::new();
        for r in rows {
            items.push(r.map_err(|e| e.to_string())?);
        }
        Ok(items)
    }

    /// Library list query: same rows as `get_all_entries(None, None, false, collection_id)` but skips
    /// `rtf_content` and non-rich `html_content` (which list/preview UI never reads).
    pub fn get_library_entries(&self, collection_id: Option<&str>) -> Result<Vec<ClipItem>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let (sql, param) = match collection_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(col_id) => (
                "SELECT id, content_type, title, text_content,
                        CASE WHEN content_type = 'rich_text' AND is_sensitive = 0 THEN html_content ELSE NULL END,
                        image_path, image_width, image_height, file_paths, is_video, file_size,
                        is_pinned, source_app, created_at, updated_at, qr_content, is_sensitive, expires_at, ocr_text, name
                 FROM entries WHERE id IN (SELECT clip_id FROM clip_collections WHERE collection_id = ?1) ORDER BY created_at DESC",
                Some(col_id),
            ),
            None => (
                "SELECT id, content_type, title, text_content,
                        CASE WHEN content_type = 'rich_text' AND is_sensitive = 0 THEN html_content ELSE NULL END,
                        image_path, image_width, image_height, file_paths, is_video, file_size,
                        is_pinned, source_app, created_at, updated_at, qr_content, is_sensitive, expires_at, ocr_text, name
                 FROM entries WHERE id NOT IN (SELECT clip_id FROM clip_collections JOIN collections ON collections.id = clip_collections.collection_id WHERE collections.pin_hash IS NOT NULL) ORDER BY created_at DESC",
                None,
            ),
        };
        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
        let map = |row: &rusqlite::Row<'_>| -> rusqlite::Result<ClipItem> {
            Ok(ClipItem {
                id: row.get(0)?,
                content_type: row.get(1)?,
                title: row.get(2)?,
                text_content: row.get(3)?,
                rtf_content: None,
                html_content: row.get(4)?,
                image_path: row.get(5)?,
                image_width: row.get(6)?,
                image_height: row.get(7)?,
                file_paths: row.get(8)?,
                is_video: row.get::<_, i32>(9)? == 1,
                file_size: row.get::<_, i64>(10)? as u64,
                is_pinned: row.get::<_, i32>(11)? == 1,
                source_app: row.get(12)?,
                created_at: row.get(13)?,
                updated_at: row.get(14)?,
                qr_content: row.get(15)?,
                is_sensitive: row.get::<_, i32>(16)? == 1,
                expires_at: row.get(17)?,
                ocr_text: row.get(18)?,
                name: row.get(19)?,
            })
        };
        let rows = match param {
            Some(col_id) => stmt.query_map(params![col_id], map),
            None => stmt.query_map([], map),
        }.map_err(|e| e.to_string())?;
        let mut items = Vec::new();
        for r in rows { items.push(r.map_err(|e| e.to_string())?); }
        Ok(items)
    }

    /// True when `id` is currently the newest non-locked clip in history.
    pub fn is_newest_unlocked(&self, id: &str) -> bool {
        self.conn.lock().ok().and_then(|c| {
            c.query_row(
                "SELECT id FROM entries WHERE id NOT IN (SELECT clip_id FROM clip_collections JOIN collections ON collections.id = clip_collections.collection_id WHERE collections.pin_hash IS NOT NULL) ORDER BY created_at DESC LIMIT 1",
                [],
                |r| r.get::<_, String>(0),
            ).ok()
        }).is_some_and(|top| top == id)
    }

    /// Counters incremented whenever expired clips or trimmed clips are deleted, so UI listeners can
    /// apply single-clip updates incrementally unless an eviction occurred.
    pub fn eviction_gens(&self) -> (u64, u64) {
        (EXPIRED_GEN.load(std::sync::atomic::Ordering::Relaxed), TRIM_GEN.load(std::sync::atomic::Ordering::Relaxed))
    }

    // --- Collections Methods ---

    pub fn list_collections(&self) -> Result<Vec<Collection>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT c.id, c.name, c.color, c.icon, (c.pin_hash IS NOT NULL) AS is_locked,
                        (SELECT COUNT(*) FROM clip_collections cc JOIN entries e ON e.id = cc.clip_id WHERE cc.collection_id = c.id) AS item_count,
                        c.created_at, c.session, c.recording
                 FROM collections c
                 ORDER BY c.created_at ASC",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map([], |row| {
                Ok(Collection {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    color: row.get(2)?,
                    icon: row.get(3)?,
                    is_locked: row.get::<_, i32>(4)? == 1,
                    item_count: row.get::<_, i64>(5)? as usize,
                    created_at: row.get(6)?,
                    session: row.get(7)?,
                    recording: row.get(8)?,
                })
            })
            .map_err(|e| e.to_string())?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r.map_err(|e| e.to_string())?);
        }
        Ok(list)
    }

    pub fn create_collection(
        &self,
        name: String,
        color: Option<String>,
        icon: Option<String>,
    ) -> Result<Collection, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let seq = COLLECTION_ID_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let id = format!("col_{}_{}", chrono::Local::now().timestamp_millis(), seq);
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

        conn.execute(
            "INSERT INTO collections (id, name, color, icon, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, name, color, icon, now],
        )
        .map_err(|e| e.to_string())?;

        Ok(Collection {
            id,
            name,
            color,
            icon,
            is_locked: false,
            item_count: 0,
            created_at: now,
            session: false,
            recording: false,
        })
    }

    // ---- Work sessions ----

    /// From now on every copy goes into this collection, and into no other. `None` ends it.
    pub fn record_into(&self, id: Option<&str>) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("UPDATE collections SET recording = (id = ?1), session = (session OR id = ?1)", params![id.unwrap_or("")]).map_err(|e| e.to_string())?;
        Ok(())
    }
    /// What a new copy brings with it: the page it is from, and its place in the session that is on. Something
    /// copied again from elsewhere belongs to where it was copied last.
    pub fn captured(&self, id: &str, page: Option<&str>) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        if let Some(page) = page { conn.execute("UPDATE entries SET source_url = ?2, source_spot = NULL WHERE id = ?1", params![id, page]).map_err(|e| e.to_string())?; }
        // Secrets are deleted after minutes; a session that keeps things is no place for them. Nor is a locked one, whose clips nobody sees arrive.
        conn.execute("INSERT OR IGNORE INTO clip_collections (clip_id, collection_id, added_at)
            SELECT e.id, c.id, strftime('%Y-%m-%d %H:%M:%f', 'now', 'localtime') FROM entries e, collections c
            WHERE e.id = ?1 AND e.is_sensitive = 0 AND c.recording = 1 AND c.pin_hash IS NULL", params![id]).map_err(|e| e.to_string())?;
        Ok(())
    }
    /// The page a clip is from, found out after it was kept, and the address of the very place on it. Secrets have none.
    pub fn came_from(&self, id: &str, page: &str, spot: Option<&str>) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("UPDATE entries SET source_url = ?2, source_spot = ?3 WHERE id = ?1 AND is_sensitive = 0", params![id, page, spot]).map(|_| ()).map_err(|e| e.to_string())
    }
    /// What to open for a clip: the place on its page, or the page.
    pub fn spot(&self, id: &str) -> Option<String> {
        self.conn.lock().ok()?.query_row("SELECT COALESCE(source_spot, source_url) FROM entries WHERE id = ?1", params![id], |r| r.get(0)).ok().flatten()
    }
    /// The pages clips came from.
    pub fn pages(&self) -> Result<Vec<(String, String)>, String> { self.pairs("SELECT id, source_url FROM entries WHERE source_url IS NOT NULL AND source_url <> ''") }
    /// The page a single clip came from, if recorded.
    pub fn page_of(&self, id: &str) -> Option<String> {
        self.conn.lock().ok()?.query_row("SELECT source_url FROM entries WHERE id = ?1 AND source_url IS NOT NULL AND source_url <> ''", params![id], |r| r.get(0)).ok()
    }
    fn pairs(&self, sql: &str) -> Result<Vec<(String, String)>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut q = conn.prepare(sql).map_err(|e| e.to_string())?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    // ---- Reminders ----

    /// Has a clip come back at a time, or not any more. A secret never does: it is gone in minutes, and a message would show it.
    pub fn set_reminder(&self, id: &str, at: Option<chrono::NaiveDateTime>) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let n = conn.execute("UPDATE entries SET remind_at = ?2, remind_rang = 0 WHERE id = ?1 AND (is_sensitive = 0 OR ?2 IS NULL)", params![id, at.map(|t| t.format(crate::remind::KEPT).to_string())]).map_err(|e| e.to_string())?;
        Ok(n > 0)
    }
    /// Every reminder, the next one first.
    pub fn reminders(&self) -> Result<Vec<crate::remind::Reminder>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut q = conn.prepare("SELECT id, remind_at, remind_rang FROM entries WHERE remind_at IS NOT NULL AND is_sensitive = 0 ORDER BY remind_at").map_err(|e| e.to_string())?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))).map_err(|e| e.to_string())?;
        Ok(rows.flatten().filter_map(|(id, at, rang)| Some(crate::remind::Reminder { id, at: chrono::NaiveDateTime::parse_from_str(&at, crate::remind::KEPT).ok()?, rang: rang != 0 })).collect())
    }
    /// The next time something has to be said.
    pub fn next_reminder(&self) -> Option<chrono::NaiveDateTime> { self.reminders().ok()?.into_iter().find(|r| !r.rang).map(|r| r.at) }
    /// The reminders whose time has come since the last look. Each is given once only.
    pub fn ring(&self, now: chrono::NaiveDateTime) -> Result<Vec<crate::remind::Reminder>, String> {
        let due: Vec<_> = self.reminders()?.into_iter().filter(|r| !r.rang && r.at <= now).collect();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        for r in &due { conn.execute("UPDATE entries SET remind_rang = 1 WHERE id = ?1", params![r.id]).map_err(|e| e.to_string())?; }
        Ok(due)
    }
    /// A clip was used after its time had come, so it needs no reminding. One whose time is still to come keeps it.
    pub fn settle_reminder(&self, id: &str) {
        if let Ok(conn) = self.conn.lock() { conn.execute("UPDATE entries SET remind_at = NULL, remind_rang = 0 WHERE id = ?1 AND remind_rang = 1", params![id]).ok(); }
    }
    /// The locked collection a clip is in.
    pub fn locked_home(&self, id: &str) -> Option<String> {
        self.conn.lock().ok()?.query_row("SELECT collection_id FROM clip_collections JOIN collections ON collections.id = collection_id WHERE clip_id = ?1 AND pin_hash IS NOT NULL", params![id], |r| r.get(0)).ok()
    }
    /// Whether a clip is kept behind a passcode, where nothing about it may be said.
    pub fn is_locked_away(&self, id: &str) -> bool {
        self.conn.lock().ok().and_then(|c| c.query_row("SELECT COUNT(*) FROM clip_collections JOIN collections ON collections.id = collection_id WHERE clip_id = ?1 AND pin_hash IS NOT NULL", params![id], |r| r.get::<_, i64>(0)).ok()).is_none_or(|n| n > 0)
    }

    // ---- Tables in pictures ----

    /// What reading a picture found: its table, or that it has none.
    /// It is kept with which reader it was, so a better one reads it anew. `own`: somebody corrected it, so it stays.
    pub fn set_table(&self, id: &str, table: Option<&crate::table::Table>, own: bool) -> Result<(), String> {
        let text = serde_json::json!({"cells": table.map(|t| &t.cells), "by": crate::table::READER, "own": own}).to_string();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("UPDATE entries SET table_json = ?2 WHERE id = ?1", params![id, text]).map_err(|e| e.to_string())?;
        Ok(())
    }
    /// The pictures that were read for a table, with what they had.
    pub fn tables(&self) -> Result<Vec<(String, Option<crate::table::Table>)>, String> {
        Ok(self.pairs("SELECT id, table_json FROM entries WHERE table_json IS NOT NULL")?.into_iter().filter_map(|(id, x)| {
            let v: serde_json::Value = serde_json::from_str(&x).ok()?;
            (v["own"] == true || v["by"] == crate::table::READER).then(|| (id, serde_json::from_value(v["cells"].clone()).ok().map(|cells| crate::table::Table { cells })))
        }).collect())
    }

    // ---- Where things were pasted ----

    pub fn pasted_into(&self, id: &str, app: &str) -> Result<(), String> {
        const KEPT: i64 = 20;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("INSERT INTO clip_pastes (clip_id, app, at) SELECT id, ?2, strftime('%Y-%m-%d %H:%M:%f', 'now', 'localtime') FROM entries WHERE id = ?1 AND is_sensitive = 0", params![id, app]).map_err(|e| e.to_string())?;
        conn.execute("UPDATE entries SET remind_at = NULL, remind_rang = 0 WHERE id = ?1 AND remind_rang = 1", params![id]).map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM clip_pastes WHERE clip_id = ?1 AND rowid NOT IN (SELECT rowid FROM clip_pastes WHERE clip_id = ?1 ORDER BY rowid DESC LIMIT ?2)", params![id, KEPT]).map_err(|e| e.to_string())?;
        Ok(())
    }
    /// The apps a clip was pasted into and when, the latest first.
    pub fn pastes(&self, id: &str) -> Result<Vec<(String, String)>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut q = conn.prepare("SELECT app, at FROM clip_pastes WHERE clip_id = ?1 ORDER BY rowid DESC").map_err(|e| e.to_string())?;
        let rows = q.query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }
    /// Forgets pastes of clips that are gone. Not at once, as a deleted clip can come back.
    pub fn sweep_pastes(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM clip_pastes WHERE clip_id NOT IN (SELECT id FROM entries)", []).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn rename_collection(&self, id: &str, new_name: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE collections SET name = ?1 WHERE id = ?2",
            params![new_name, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_collection(&self, id: &str, delete_clips: bool) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        if delete_clips {
            conn.execute(
                "DELETE FROM entries WHERE id IN (SELECT clip_id FROM clip_collections WHERE collection_id = ?1)",
                params![id],
            )
            .map_err(|e| e.to_string())?;
        }
        conn.execute(
            "DELETE FROM clip_collections WHERE collection_id = ?1",
            params![id],
        )
        .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM collections WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn update_collection_color(&self, id: &str, color: Option<String>) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE collections SET color = ?1 WHERE id = ?2",
            params![color, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_collection_pin(&self, id: &str, pin: &str) -> Result<String, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let salt = generate_pin_salt();
        let hash = hash_pin_with_salt(pin, &salt);

        let recovery_code = generate_recovery_code();
        let clean_recovery = normalize_recovery_code(&recovery_code);
        let rec_salt = generate_pin_salt();
        let rec_hash = hash_pin_with_salt(&clean_recovery, &rec_salt);

        conn.execute(
            "UPDATE collections SET pin_hash = ?1, pin_salt = ?2, recovery_hash = ?3, recovery_salt = ?4 WHERE id = ?5",
            params![hash, salt, rec_hash, rec_salt, id],
        )
        .map_err(|e| e.to_string())?;

        Ok(recovery_code)
    }

    pub fn change_collection_pin(&self, id: &str, pin: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let salt = generate_pin_salt();
        let hash = hash_pin_with_salt(pin, &salt);
        conn.execute(
            "UPDATE collections SET pin_hash = ?1, pin_salt = ?2 WHERE id = ?3",
            params![hash, salt, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn verify_collection_pin(&self, id: &str, pin: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT pin_hash, pin_salt FROM collections WHERE id = ?1")
            .map_err(|e| e.to_string())?;
        let result = stmt.query_row(params![id], |row| {
            let hash: Option<String> = row.get(0)?;
            let salt: Option<String> = row.get(1)?;
            Ok((hash, salt))
        });

        match result {
            Ok((Some(expected_hash), Some(salt))) => {
                let candidate_hash = hash_pin_with_salt(pin, &salt);
                Ok(expected_hash == candidate_hash)
            }
            Ok((None, _)) => Ok(true),
            _ => Err("Collection not found".to_string()),
        }
    }

    pub fn verify_collection_recovery_code(&self, id: &str, recovery_code: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT recovery_hash, recovery_salt FROM collections WHERE id = ?1")
            .map_err(|e| e.to_string())?;
        let result = stmt.query_row(params![id], |row| {
            let hash: Option<String> = row.get(0)?;
            let salt: Option<String> = row.get(1)?;
            Ok((hash, salt))
        });

        match result {
            Ok((Some(expected_hash), Some(salt))) => {
                let clean = normalize_recovery_code(recovery_code);
                if clean.is_empty() {
                    return Ok(false);
                }
                let candidate_hash = hash_pin_with_salt(&clean, &salt);
                Ok(expected_hash == candidate_hash)
            }
            _ => Ok(false),
        }
    }

    pub fn reset_collection_passcode(&self, id: &str, recovery_code: &str, new_pin: &str) -> Result<String, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT recovery_hash, recovery_salt FROM collections WHERE id = ?1")
            .map_err(|e| e.to_string())?;
        let (expected_hash, salt) = stmt
            .query_row(params![id], |row| {
                let hash: Option<String> = row.get(0)?;
                let salt: Option<String> = row.get(1)?;
                Ok((hash, salt))
            })
            .map_err(|_| "Collection not found".to_string())?;

        let expected_hash = expected_hash.ok_or_else(|| "Collection has no recovery code configured".to_string())?;
        let salt = salt.ok_or_else(|| "Collection recovery salt missing".to_string())?;

        let clean = normalize_recovery_code(recovery_code);
        if clean.is_empty() {
            return Err("Invalid recovery code".to_string());
        }
        let candidate_hash = hash_pin_with_salt(&clean, &salt);
        if expected_hash != candidate_hash {
            return Err("Invalid recovery code".to_string());
        }

        let pin_salt = generate_pin_salt();
        let pin_hash = hash_pin_with_salt(new_pin, &pin_salt);

        let new_recovery_code = generate_recovery_code();
        let clean_new_recovery = normalize_recovery_code(&new_recovery_code);
        let new_rec_salt = generate_pin_salt();
        let new_rec_hash = hash_pin_with_salt(&clean_new_recovery, &new_rec_salt);

        conn.execute(
            "UPDATE collections SET pin_hash = ?1, pin_salt = ?2, recovery_hash = ?3, recovery_salt = ?4 WHERE id = ?5",
            params![pin_hash, pin_salt, new_rec_hash, new_rec_salt, id],
        )
        .map_err(|e| e.to_string())?;

        Ok(new_recovery_code)
    }

    pub fn remove_collection_pin(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE collections SET pin_hash = NULL, pin_salt = NULL, recovery_hash = NULL, recovery_salt = NULL WHERE id = ?1",
            params![id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn add_clip_to_collection(&self, clip_id: &str, collection_id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        conn.execute(
            "INSERT OR IGNORE INTO clip_collections (clip_id, collection_id, added_at)
             VALUES (?1, ?2, ?3)",
            params![clip_id, collection_id, now],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn add_clips_to_collection(&self, clip_ids: &[String], collection_id: &str) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        for cid in clip_ids {
            tx.execute(
                "INSERT OR IGNORE INTO clip_collections (clip_id, collection_id, added_at)
                 VALUES (?1, ?2, ?3)",
                params![cid, collection_id, now],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn remove_clip_from_collection(&self, clip_id: &str, collection_id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "DELETE FROM clip_collections WHERE clip_id = ?1 AND collection_id = ?2",
            params![clip_id, collection_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_clip_collection_ids(&self, clip_id: &str) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT collection_id FROM clip_collections WHERE clip_id = ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![clip_id], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut ids = Vec::new();
        for r in rows {
            ids.push(r.map_err(|e| e.to_string())?);
        }
        Ok(ids)
    }

    // --- Snippets Methods ---

    fn snippet_from_row(row: &rusqlite::Row) -> rusqlite::Result<Snippet> {
        Ok(Snippet {
            id: row.get(0)?,
            name: row.get(1)?,
            keyword: row.get(2)?,
            content: row.get(3)?,
            tags: serde_json::from_str::<Vec<String>>(&row.get::<_, String>(4)?)
                .unwrap_or_default(),
            icon: row.get(5)?,
            use_count: row.get::<_, i64>(6)? as u64,
            last_used_at: row.get(7)?,
            show_confirmation: row.get::<_, i32>(8)? == 1,
            created_at: row.get(9)?,
            updated_at: row.get(10)?,
        })
    }

    pub fn list_snippets(&self) -> Result<Vec<Snippet>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, keyword, content, tags, icon, use_count, last_used_at,
                        show_confirmation, created_at, updated_at
                 FROM snippets
                 ORDER BY COALESCE(last_used_at, created_at) DESC, created_at DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], Self::snippet_from_row).map_err(|e| e.to_string())?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r.map_err(|e| e.to_string())?);
        }
        Ok(list)
    }

    pub fn create_snippet(
        &self,
        name: String,
        keyword: String,
        content: String,
        tags: Vec<String>,
        icon: Option<String>,
        show_confirmation: bool,
    ) -> Result<Snippet, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let id = format!("snip_{}", chrono::Local::now().timestamp_millis());
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let tags_json = serde_json::to_string(&tags).unwrap_or_else(|_| "[]".to_string());
        conn.execute(
            "INSERT INTO snippets (id, name, keyword, content, tags, icon, show_confirmation, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            params![
                id,
                name,
                keyword,
                content,
                tags_json,
                icon,
                if show_confirmation { 1 } else { 0 },
                now,
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(Snippet {
            id,
            name,
            keyword,
            content,
            tags,
            icon,
            use_count: 0,
            last_used_at: None,
            show_confirmation,
            created_at: now.clone(),
            updated_at: now,
        })
    }

    pub fn update_snippet(
        &self,
        id: &str,
        name: String,
        keyword: String,
        content: String,
        tags: Vec<String>,
        icon: Option<String>,
        show_confirmation: bool,
    ) -> Result<Snippet, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let tags_json = serde_json::to_string(&tags).unwrap_or_else(|_| "[]".to_string());
        conn.execute(
            "UPDATE snippets
             SET name = ?1, keyword = ?2, content = ?3, tags = ?4, icon = ?5,
                 show_confirmation = ?6, updated_at = ?7
             WHERE id = ?8",
            params![
                name,
                keyword,
                content,
                tags_json,
                icon,
                if show_confirmation { 1 } else { 0 },
                now,
                id,
            ],
        )
        .map_err(|e| e.to_string())?;

        let mut stmt = conn
            .prepare(
                "SELECT id, name, keyword, content, tags, icon, use_count, last_used_at,
                        show_confirmation, created_at, updated_at
                 FROM snippets WHERE id = ?1",
            )
            .map_err(|e| e.to_string())?;
        let snippet = stmt
            .query_row(params![id], Self::snippet_from_row)
            .map_err(|e| e.to_string())?;
        Ok(snippet)
    }

    pub fn delete_snippet(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM snippets WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn record_snippet_use(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE snippets
             SET use_count = use_count + 1,
                 last_used_at = datetime('now', 'localtime')
             WHERE id = ?1",
            params![id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Most recent captured text clips (newest first) — powers the
    /// `{clipboard}` / `{clipboard offset=N}` snippet placeholders.
    pub fn get_recent_clip_texts(&self, limit: usize) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let lim = (limit as i64).clamp(1, 200);
        let mut stmt = conn
            .prepare(
                "SELECT text_content FROM entries
                 WHERE content_type IN ('text','code','rich_text','link','email','color')
                   AND text_content IS NOT NULL AND TRIM(text_content) != ''
                 ORDER BY created_at DESC, rowid DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![lim], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn update_entry_text(&self, id: &str, new_text: &str) -> Result<(), String> {
        // A color, link or address is one only as long as it reads as one.
        let kind = Some(crate::watcher::classify_text_content(new_text, None, None, None)).filter(|k| matches!(k.as_str(), "color" | "link" | "email")).unwrap_or_else(|| "text".into());
        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        let first_line = new_text
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();

        conn.execute(
            "UPDATE entries
             SET merged_lens = CASE WHEN text_content IS ?1 THEN merged_lens END, text_content = ?1, title = ?2, file_size = ?4,
                 html_content = NULL, rtf_content = NULL,
                 content_type = CASE WHEN content_type = 'rich_text' THEN 'text' WHEN content_type IN ('color', 'link', 'email') THEN ?5 ELSE content_type END,
                 updated_at = datetime('now', 'localtime')
             WHERE id = ?3",
            params![new_text, first_line, id, new_text.len() as i64, kind],
        )
        .map_err(|e| e.to_string())?;

        bump_store_version();
        Ok(())
    }

    /// Calls a clip something, or nothing again. Its contents and its own title stay as they are.
    pub fn rename_entry(&self, id: &str, name: Option<&str>) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("UPDATE entries SET name = ?1 WHERE id = ?2", params![name.map(str::trim).filter(|n| !n.is_empty()), id]).map_err(|e| e.to_string())?;
        bump_store_version();
        Ok(())
    }
    /// Which open collections each clip is in, by name.
    pub fn memberships(&self) -> Result<Vec<(String, String)>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut q = conn.prepare("SELECT clip_id, name FROM clip_collections JOIN collections ON collections.id = collection_id WHERE pin_hash IS NULL").map_err(|e| e.to_string())?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    /// Deletes clips in a way that `put_back` can undo.
    pub fn take_entries(&self, ids: &[String]) -> Result<Deleted, String> {
        let mut gone = Deleted::default();
        (gone.ids, gone.at) = (ids.to_vec(), Some(std::time::Instant::now()));
        {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            for id in ids {
                for row in raw_rows(&conn, "entries", "id", id)? {
                    let picture = row.iter().find(|c| c.0 == "image_path").and_then(|c| match &c.1 { rusqlite::types::Value::Text(p) => Some(PathBuf::from(p)), _ => None });
                    if let Some(p) = picture && let (Some(dir), Some(file)) = (p.parent(), p.file_name()) {
                        let held = dir.join(HELD).join(file);
                        // One that can't be set aside stays where it is until the rows go, and is then lost as before.
                        if fs::create_dir_all(dir.join(HELD)).is_ok() && fs::rename(&p, &held).is_ok() { gone.files.push((p, held)) }
                    }
                    gone.rows.push(("entries", row));
                }
                for row in raw_rows(&conn, "clip_collections", "clip_id", id)? { gone.rows.push(("clip_collections", row)) }
            }
        }
        if let Err(why) = self.bulk_delete_entries(ids) { self.put_back(&mut gone).ok(); return Err(why) }
        Ok(gone)
    }
    pub fn take_snippet(&self, id: &str) -> Result<Deleted, String> {
        let rows = raw_rows(&*self.conn.lock().map_err(|e| e.to_string())?, "snippets", "id", id)?;
        self.delete_snippet(id)?;
        Ok(Deleted { rows: rows.into_iter().map(|r| ("snippets", r)).collect(), ids: vec![id.into()], at: Some(std::time::Instant::now()), files: vec![] })
    }
    /// Puts back everything a delete took, where it was. The answer says how many clips or snippets that is.
    pub fn put_back(&self, gone: &mut Deleted) -> Result<usize, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let mut count = 0;
        for (table, row) in &gone.rows {
            // A secret whose time came meanwhile stays gone.
            if row.iter().any(|c| c.0 == "expires_at" && matches!(&c.1, rusqlite::types::Value::Text(t) if *t <= now)) { continue }
            let names: Vec<&str> = row.iter().map(|c| &*c.0).collect();
            let marks = vec!["?"; row.len()].join(", ");
            let done = tx.execute(&format!("INSERT OR IGNORE INTO {table} ({}) VALUES ({marks})", names.join(", ")), rusqlite::params_from_iter(row.iter().map(|c| &c.1)));
            match done {
                Ok(n) => if *table != "clip_collections" { count += n },
                // Its collection, or the clip itself, isn't there any more.
                Err(_) if *table == "clip_collections" => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        for (at, held) in std::mem::take(&mut gone.files) { if fs::rename(&held, &at).is_err() { gone.files.push((at, held)) } }
        bump_store_version();
        Ok(count)
    }
    /// Pictures of deletes that nobody can undo any more, from the last run.
    pub fn sweep_held(media: &std::path::Path) { let _ = fs::remove_dir_all(media.join(HELD)); }

    pub fn toggle_pin(&self, id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        let current_pinned: i32 = conn
            .query_row("SELECT is_pinned FROM entries WHERE id = ?1", params![id], |row| row.get(0))
            .map_err(|e| e.to_string())?;

        let new_pinned = if current_pinned == 1 { 0 } else { 1 };

        conn.execute(
            "UPDATE entries SET is_pinned = ?1 WHERE id = ?2",
            params![new_pinned, id],
        )
        .map_err(|e| e.to_string())?;

        bump_store_version();
        Ok(new_pinned == 1)
    }

    pub fn bulk_pin_entries(&self, ids: &[String], pin: bool) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let pin_val = if pin { 1 } else { 0 };

        for id in ids {
            tx.execute(
                "UPDATE entries SET is_pinned = ?1 WHERE id = ?2",
                params![pin_val, id],
            )
            .map_err(|e| e.to_string())?;
        }

        tx.commit().map_err(|e| e.to_string())?;
        bump_store_version();
        Ok(())
    }

    pub fn bump_entry(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        conn.execute(
            "UPDATE entries SET created_at = strftime('%Y-%m-%d %H:%M:%f', 'now', 'localtime') WHERE id = ?1",
            params![id],
        )
        .map_err(|e| e.to_string())?;

        bump_store_version();
        Ok(())
    }

    pub fn find_and_bump_duplicate(&self, item: &ClipItem) -> Result<Option<ClipItem>, String> {
        let _ = self.cleanup_expired_entries();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        let mut existing_id: Option<String> = None;

        if item.content_type == "image" {
            if let (Some(w), Some(h)) = (item.image_width, item.image_height) {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, image_path FROM entries
                         WHERE content_type = 'image' AND image_width = ?1 AND image_height = ?2 AND file_size = ?3
                         ORDER BY created_at DESC LIMIT 1",
                    )
                    .map_err(|e| e.to_string())?;

                let found = stmt
                    .query_row(params![w, h, item.file_size as i64], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                    })
                    .ok();

                if let Some((id, path)) = found {
                    if let (Some(existing_p), Some(new_p)) = (path, &item.image_path) {
                        if &existing_p == new_p || fs::metadata(existing_p).is_ok() {
                            existing_id = Some(id);
                        }
                    } else {
                        existing_id = Some(id);
                    }
                }
            }
        } else if item.content_type == "file" {
            if let Some(ref fps) = item.file_paths {
                let mut stmt = conn
                    .prepare(
                        "SELECT id FROM entries
                         WHERE content_type = 'file' AND file_paths = ?1
                         ORDER BY created_at DESC LIMIT 1",
                    )
                    .map_err(|e| e.to_string())?;
                existing_id = stmt.query_row(params![fps], |row| row.get(0)).ok();
            }
        } else if item.content_type == "rich_text" {
            if let Some(ref html) = item.html_content {
                let mut stmt = conn
                    .prepare(
                        "SELECT id FROM entries
                         WHERE content_type = 'rich_text' AND html_content = ?1
                         ORDER BY created_at DESC LIMIT 1",
                    )
                    .map_err(|e| e.to_string())?;
                existing_id = stmt.query_row(params![html], |row| row.get(0)).ok();
            }
            if existing_id.is_none() {
                if let Some(ref txt) = item.text_content {
                    let mut stmt = conn
                        .prepare(
                            "SELECT id FROM entries
                             WHERE content_type = 'rich_text' AND text_content = ?1
                             ORDER BY created_at DESC LIMIT 1",
                        )
                        .map_err(|e| e.to_string())?;
                    existing_id = stmt.query_row(params![txt], |row| row.get(0)).ok();
                }
            }
        } else {
            // Text / link / email / color / code
            if let Some(ref txt) = item.text_content {
                if !txt.is_empty() {
                    let mut stmt = conn
                        .prepare(
                            "SELECT id FROM entries
                             WHERE text_content = ?1 AND is_sensitive = 0
                             ORDER BY created_at DESC LIMIT 1",
                        )
                        .map_err(|e| e.to_string())?;
                    existing_id = stmt.query_row(params![txt], |row| row.get(0)).ok();
                }
            }
        }

        if let Some(ref id) = existing_id {
            // Bump the existing entry
            conn.execute(
                "UPDATE entries SET created_at = strftime('%Y-%m-%d %H:%M:%f', 'now', 'localtime'), updated_at = strftime('%Y-%m-%d %H:%M:%f', 'now', 'localtime') WHERE id = ?1",
                params![id],
            )
            .map_err(|e| e.to_string())?;

            // Fetch the updated entry
            let mut stmt = conn
                .prepare(
                    "SELECT id, content_type, title, text_content, rtf_content, html_content,
                            image_path, image_width, image_height, file_paths, is_video, file_size,
                            is_pinned, source_app, created_at, updated_at, qr_content, is_sensitive, expires_at, ocr_text, name
                     FROM entries WHERE id = ?1",
                )
                .map_err(|e| e.to_string())?;

            let updated_item = stmt
                .query_row(params![id], |row| {
                    Ok(ClipItem {
                        id: row.get(0)?,
                        content_type: row.get(1)?,
                        title: row.get(2)?,
                        text_content: row.get(3)?,
                        rtf_content: row.get(4)?,
                        html_content: row.get(5)?,
                        image_path: row.get(6)?,
                        image_width: row.get(7)?,
                        image_height: row.get(8)?,
                        file_paths: row.get(9)?,
                        is_video: row.get::<_, i32>(10)? == 1,
                        file_size: row.get::<_, i64>(11)? as u64,
                        is_pinned: row.get::<_, i32>(12)? == 1,
                        source_app: row.get(13)?,
                        created_at: row.get(14)?,
                        updated_at: row.get(15)?,
                        qr_content: row.get(16)?,
                        is_sensitive: row.get::<_, i32>(17)? == 1,
                        expires_at: row.get(18)?,
                        ocr_text: row.get(19)?,
                        name: row.get(20)?,
                    })
                })
                .map_err(|e| e.to_string())?;

            bump_store_version();
            return Ok(Some(updated_item));
        }

        Ok(None)
    }

    pub fn get_entry_by_id(&self, id: &str) -> Result<Option<ClipItem>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, content_type, title, text_content, rtf_content, html_content,
                        image_path, image_width, image_height, file_paths, is_video, file_size,
                        is_pinned, source_app, created_at, updated_at, qr_content, is_sensitive, expires_at, ocr_text, name
                 FROM entries WHERE id = ?1",
            )
            .map_err(|e| e.to_string())?;

        let item = stmt
            .query_row(params![id], |row| {
                Ok(ClipItem {
                    id: row.get(0)?,
                    content_type: row.get(1)?,
                    title: row.get(2)?,
                    text_content: row.get(3)?,
                    rtf_content: row.get(4)?,
                    html_content: row.get(5)?,
                    image_path: row.get(6)?,
                    image_width: row.get(7)?,
                    image_height: row.get(8)?,
                    file_paths: row.get(9)?,
                    is_video: row.get::<_, i32>(10)? == 1,
                    file_size: row.get::<_, i64>(11)? as u64,
                    is_pinned: row.get::<_, i32>(12)? == 1,
                    source_app: row.get(13)?,
                    created_at: row.get(14)?,
                    updated_at: row.get(15)?,
                    qr_content: row.get(16)?,
                    is_sensitive: row.get::<_, i32>(17)? == 1,
                    expires_at: row.get(18)?,
                    ocr_text: row.get(19)?,
                    name: row.get(20)?,
                })
            })
            .ok();

        Ok(item)
    }

    pub fn get_current_ocr_text(&self, id: &str) -> Result<Option<String>, String> {
        use rusqlite::OptionalExtension;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row("SELECT ocr_text FROM entries WHERE id = ?1 AND ocr_engine = 'ppocrv6-small-1'", [id], |row| row.get::<_, Option<String>>(0))
            .optional().map(|value| value.flatten()).map_err(|e| e.to_string())
    }

    pub fn update_ocr_text(&self, id: &str, ocr_text: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE entries SET ocr_text = ?1, ocr_engine = 'ppocrv6-small-1', updated_at = datetime('now', 'localtime') WHERE id = ?2",
            params![ocr_text, id],
        )
        .map_err(|e| e.to_string())?;
        bump_store_version();
        Ok(())
    }

    /// Words copied right after something that was in the history already: both become a new clip, and the
    /// old one stays as it was. When it holds the words already, it only comes to the top.
    pub fn merge_into_new(&self, id: &str, new: &mut ClipItem, words: &str) -> Result<ClipItem, String> {
        let old = self.get_entry_by_id(id)?.ok_or("The clip is gone")?;
        let text = old.text_content.unwrap_or_default();
        if holds(&text, words) { self.bump_entry(id)?; return self.get_entry_by_id(id)?.ok_or_else(|| "The clip is gone".into()) }
        let both = if text.is_empty() { words.to_owned() } else { format!("{text}\n{words}") };
        new.content_type = if old.content_type == "code" && new.content_type == "code" { "code" } else { "text" }.into();
        (new.title, new.file_size) = (format_clean_title(&both, &new.content_type), both.len() as u64);
        (new.html_content, new.rtf_content, new.text_content) = (None, None, Some(both));
        self.insert_entry(new)?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let was: Option<String> = conn.query_row("SELECT merged_lens FROM entries WHERE id = ?1", params![id], |r| r.get(0)).unwrap_or_default();
        conn.execute("UPDATE entries SET merged_lens = ?2 WHERE id = ?1", params![new.id, lens_with(&text, was.as_deref(), words)]).map_err(|e| e.to_string())?;
        Ok(new.clone())
    }

    /// How many copies each joined clip holds.
    pub fn merged(&self) -> Result<Vec<(String, usize)>, String> { Ok(self.pairs("SELECT id, merged_lens FROM entries WHERE merged_lens IS NOT NULL")?.into_iter().map(|(id, x)| (id, x.split(',').count())).collect()) }
    /// The same for a single clip.
    pub fn merged_in(&self, id: &str) -> Option<usize> {
        self.conn.lock().ok()?.query_row("SELECT merged_lens FROM entries WHERE id = ?1", params![id], |r| r.get::<_, Option<String>>(0)).ok().flatten().map(|x| x.split(',').count())
    }
    /// Takes a joined clip apart again. The clip itself keeps the first copy, with its name, reminder and page; the
    /// others become clips of their own right above it, as much a favorite and in the same collections.
    /// Gives all of them, in the order they were copied.
    pub fn split_merged(&self, id: &str) -> Result<Vec<String>, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let (text, lens, app, when): (Option<String>, Option<String>, Option<String>, String) = tx.query_row("SELECT text_content, merged_lens, source_app, created_at FROM entries WHERE id = ?1 AND is_sensitive = 0",
            params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(|_| "The clip is gone")?;
        let text = text.unwrap_or_default();
        let parts = copies(&text, lens.as_deref()).ok_or("This clip can’t be split")?;
        // A millisecond apart, so that they stay in order and the last one stands where the clip did.
        let end = chrono::NaiveDateTime::parse_from_str(&when, "%Y-%m-%d %H:%M:%S%.f").unwrap_or_else(|_| chrono::Local::now().naive_local());
        let mut ids = vec![];
        for (n, part) in parts.iter().enumerate() {
            let kind = crate::watcher::classify_text_content(part, None, None, app.as_deref());
            let title = format_clean_title(part, &kind);
            let at = (end - chrono::Duration::milliseconds((parts.len() - 1 - n) as i64)).format("%Y-%m-%d %H:%M:%S%.3f").to_string();
            if n == 0 {
                tx.execute("UPDATE entries SET merged_lens = NULL, content_type = ?2, title = ?3, text_content = ?4, file_size = ?5, created_at = ?6 WHERE id = ?1", params![id, kind, title, part, part.len() as i64, at]).map_err(|e| e.to_string())?;
                ids.push(id.to_owned());
                continue;
            }
            let new = crate::watcher::uuid_v4();
            tx.execute("INSERT INTO entries (id, content_type, title, text_content, file_size, is_video, is_pinned, is_sensitive, source_app, created_at, updated_at)
                SELECT ?2, ?3, ?4, ?5, ?6, 0, is_pinned, 0, source_app, ?7, ?7 FROM entries WHERE id = ?1", params![id, new, kind, title, part, part.len() as i64, at]).map_err(|e| e.to_string())?;
            tx.execute("INSERT INTO clip_collections (clip_id, collection_id, added_at) SELECT ?2, collection_id, added_at FROM clip_collections WHERE clip_id = ?1", params![id, new]).map_err(|e| e.to_string())?;
            ids.push(new);
        }
        tx.commit().map_err(|e| e.to_string())?;
        drop(conn);
        bump_store_version();
        Ok(ids)
    }

    pub fn append_to_clip(&self, id: &str, new_text: &str) -> Result<ClipItem, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT text_content, content_type, merged_lens FROM entries WHERE id = ?1")
            .map_err(|e| e.to_string())?;

        let (old_text, content_type, was) = stmt
            .query_row(params![id], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;

        // Delayed format notifications and a re-copy of a merged component
        // must never append the same payload twice. Match whole newline-bound
        // blocks, rather than substrings ("key" must still append after "keyboard").
        let already_present = old_text.as_deref().is_some_and(|old| holds(old, new_text));
        let lens = lens_with(old_text.as_deref().unwrap_or_default(), was.as_deref(), new_text);
        let merged_text = match old_text {
            Some(t) if already_present => t,
            Some(t) if !t.is_empty() => format!("{}\n{}", t, new_text),
            _ => new_text.to_string(),
        };
        // Code stays code; two links, or words that lost their formatting, are plain text.
        let kind = if content_type == "code" { "code" } else { "text" };
        let new_title = format_clean_title(&merged_text, kind);
        let new_size = merged_text.len() as u64;
        if already_present {
            drop(stmt);
            drop(conn);
            self.bump_entry(id)?;
            return self.get_entry_by_id(id)?.ok_or_else(|| "Failed to reload merged clip".to_string());
        }

        conn.execute(
            "UPDATE entries SET content_type = ?5, merged_lens = ?6, text_content = ?1, title = ?2, file_size = ?3, html_content = NULL, rtf_content = NULL, created_at = strftime('%Y-%m-%d %H:%M:%f', 'now', 'localtime'), updated_at = strftime('%Y-%m-%d %H:%M:%f', 'now', 'localtime') WHERE id = ?4",
            params![merged_text, new_title, new_size as i64, id, kind, lens],
        )
        .map_err(|e| e.to_string())?;

        drop(stmt);
        drop(conn);

        bump_store_version();
        self.get_entry_by_id(id)?
            .ok_or_else(|| "Failed to reload merged clip".to_string())
    }

    pub fn delete_entry(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        // Secure overwrite if sensitive
        let is_sensitive: bool = conn
            .query_row(
                "SELECT is_sensitive FROM entries WHERE id = ?1",
                params![id],
                |row| row.get::<_, i32>(0).map(|v| v == 1),
            )
            .unwrap_or(false);

        if is_sensitive {
            conn.execute(
                "UPDATE entries SET title = '••••••••', text_content = '••••••••', rtf_content = NULL, html_content = NULL, qr_content = NULL, name = NULL, ocr_text = NULL WHERE id = ?1",
                params![id],
            )
            .ok();
        }

        // If it has an image path, remove the file
        if let Ok(path) = conn.query_row::<Option<String>, _, _>(
            "SELECT image_path FROM entries WHERE id = ?1",
            params![id],
            |row| row.get(0),
        ) {
            if let Some(p) = path {
                let _ = fs::remove_file(p);
            }
        }

        conn.execute("DELETE FROM entries WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;

        bump_store_version();
        Ok(())
    }

    pub fn bulk_delete_entries(&self, ids: &[String]) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;

        for id in ids {
            let is_sensitive: bool = tx
                .query_row(
                    "SELECT is_sensitive FROM entries WHERE id = ?1",
                    params![id],
                    |row| row.get::<_, i32>(0).map(|v| v == 1),
                )
                .unwrap_or(false);

            if is_sensitive {
                tx.execute(
                    "UPDATE entries SET title = '••••••••', text_content = '••••••••', rtf_content = NULL, html_content = NULL, qr_content = NULL, name = NULL, ocr_text = NULL WHERE id = ?1",
                    params![id],
                )
                .ok();
            }

            if let Ok(path) = tx.query_row::<Option<String>, _, _>(
                "SELECT image_path FROM entries WHERE id = ?1",
                params![id],
                |row| row.get(0),
            ) {
                if let Some(p) = path {
                    let _ = fs::remove_file(p);
                }
            }

            tx.execute("DELETE FROM entries WHERE id = ?1", params![id])
                .map_err(|e| e.to_string())?;
        }

        tx.commit().map_err(|e| e.to_string())?;
        bump_store_version();
        Ok(())
    }

    pub fn export_backup(&self) -> Result<BackupPayload, String> {
        use base64::Engine;
        let clips = self.get_all_entries(None, None, false, None)?;
        let mut entries = Vec::with_capacity(clips.len());

        for c in clips {
            if c.is_sensitive {
                continue;
            }

            let mut image_base64 = None;
            if c.content_type == "image" {
                if let Some(ref p) = c.image_path {
                    if let Ok(bytes) = fs::read(p) {
                        image_base64 = Some(base64::engine::general_purpose::STANDARD.encode(&bytes));
                    }
                }
            }

            entries.push(BackupEntry {
                id: c.id,
                content_type: c.content_type,
                title: c.title,
                text_content: c.text_content,
                rtf_content: c.rtf_content,
                html_content: c.html_content,
                image_base64,
                image_width: c.image_width,
                image_height: c.image_height,
                file_paths: c.file_paths,
                is_video: c.is_video,
                file_size: c.file_size,
                is_pinned: c.is_pinned,
                source_app: c.source_app,
                created_at: c.created_at,
                updated_at: c.updated_at,
                qr_content: c.qr_content,
                ocr_text: c.ocr_text,
                name: c.name,
            });
        }

        let total_items = entries.len();
        // Include snippets in backup (expansion flag intentionally excluded)
        let snippets = self.list_snippets().unwrap_or_default();

        // Include unlocked collections and their clip memberships.
        // PIN-locked collections and their items remain private and excluded.
        let collections = {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            let exported_ids: std::collections::HashSet<&str> =
                entries.iter().map(|e| e.id.as_str()).collect();
            let mut stmt = conn
                .prepare(
                    "SELECT id, name, color, icon, created_at
                     FROM collections
                     WHERE pin_hash IS NULL
                     ORDER BY created_at ASC",
                )
                .map_err(|e| e.to_string())?;
            let mut cols: Vec<BackupCollection> = stmt
                .query_map([], |row| {
                    Ok(BackupCollection {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        color: row.get(2)?,
                        icon: row.get(3)?,
                        created_at: row.get(4)?,
                        clip_ids: Vec::new(),
                    })
                })
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .collect();

            let mut mem_stmt = conn
                .prepare("SELECT clip_id FROM clip_collections WHERE collection_id = ?1")
                .map_err(|e| e.to_string())?;
            for col in &mut cols {
                if let Ok(rows) = mem_stmt.query_map(params![&col.id], |r| r.get::<_, String>(0)) {
                    col.clip_ids = rows
                        .filter_map(Result::ok)
                        .filter(|cid| exported_ids.contains(cid.as_str()))
                        .collect();
                }
            }
            cols
        };

        Ok(BackupPayload {
            version: 3,
            app: "Carbon".to_string(),
            exported_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            total_items,
            entries,
            snippets,
            collections,
        })
    }

    pub fn import_backup(&self, payload: BackupPayload, media_dir: &std::path::Path) -> Result<ImportResult, String> {
        use base64::Engine;
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        fs::create_dir_all(media_dir).ok();

        let total_in_file = payload.entries.len();
        let mut imported_count = 0;

        for entry in payload.entries {
            let mut image_path = None;
            if entry.content_type == "image" {
                if let Some(ref b64) = entry.image_base64 {
                    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) {
                        let img_name = format!("img_{}.png", entry.id);
                        let full_path = media_dir.join(&img_name);
                        if fs::write(&full_path, bytes).is_ok() {
                            image_path = Some(full_path.to_string_lossy().to_string());
                        }
                    }
                }
            }

            let res = tx.execute(
                "INSERT INTO entries (
                    id, content_type, title, text_content, rtf_content, html_content,
                    image_path, image_width, image_height, file_paths, is_video, file_size,
                    is_pinned, source_app, created_at, updated_at, qr_content, is_sensitive, expires_at, ocr_text, name
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, 0, NULL, ?18, ?19)
                ON CONFLICT(id) DO UPDATE SET
                    content_type=excluded.content_type, title=excluded.title, text_content=excluded.text_content,
                    rtf_content=excluded.rtf_content, html_content=excluded.html_content,
                    image_path=excluded.image_path, image_width=excluded.image_width, image_height=excluded.image_height,
                    file_paths=excluded.file_paths, is_video=excluded.is_video, file_size=excluded.file_size,
                    is_pinned=excluded.is_pinned, source_app=excluded.source_app,
                    created_at=excluded.created_at, updated_at=excluded.updated_at, qr_content=excluded.qr_content,
                    is_sensitive=excluded.is_sensitive, expires_at=excluded.expires_at, ocr_text=excluded.ocr_text, ocr_engine=NULL, name=COALESCE(excluded.name, entries.name),
                    merged_lens=CASE WHEN excluded.text_content IS entries.text_content THEN entries.merged_lens END",
                params![
                    entry.id,
                    entry.content_type,
                    entry.title,
                    entry.text_content,
                    entry.rtf_content,
                    entry.html_content,
                    image_path,
                    entry.image_width,
                    entry.image_height,
                    entry.file_paths,
                    if entry.is_video { 1 } else { 0 },
                    entry.file_size as i64,
                    if entry.is_pinned { 1 } else { 0 },
                    entry.source_app,
                    entry.created_at,
                    entry.updated_at,
                    entry.qr_content,
                    entry.ocr_text,
                    entry.name,
                ],
            );

            if res.is_ok() {
                imported_count += 1;
            }
        }

        // Import snippets (expansion enabled flag is never stored/restored)
        for sn in payload.snippets {
            let tags_json = serde_json::to_string(&sn.tags).unwrap_or_else(|_| "[]".to_string());
            let _ = tx.execute(
                "INSERT OR REPLACE INTO snippets (id, name, keyword, content, tags, icon, use_count, last_used_at, show_confirmation, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    sn.id,
                    sn.name,
                    sn.keyword,
                    sn.content,
                    tags_json,
                    sn.icon,
                    sn.use_count as i64,
                    sn.last_used_at,
                    if sn.show_confirmation { 1 } else { 0 },
                    sn.created_at,
                    sn.updated_at,
                ],
            );
        }

        // Import unlocked collections and clip memberships (v3+ backups).
        // Older v1/v2 backups omit `collections` and deserialize as an empty Vec.
        for col in payload.collections {
            let _ = tx.execute(
                "INSERT INTO collections (id, name, color, icon, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    color = COALESCE(excluded.color, collections.color),
                    icon = COALESCE(excluded.icon, collections.icon)",
                params![col.id, col.name, col.color, col.icon, col.created_at],
            );
            for clip_id in col.clip_ids {
                let _ = tx.execute(
                    "INSERT OR IGNORE INTO clip_collections (clip_id, collection_id)
                     SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM entries WHERE id = ?1)",
                    params![clip_id, col.id],
                );
            }
        }

        tx.commit().map_err(|e| e.to_string())?;
        bump_store_version();
        Ok(ImportResult {
            imported_count,
            total_in_file,
        })
    }

    /// Entries that retention / clear-history must never delete: favorites
    /// (`is_pinned = 1`) and anything stored in a locked collection
    /// (`collections.pin_hash IS NOT NULL`). Items in open collections are
    /// ordinary history — open collections are just grouping — so they stay
    /// evictable like everything else.
    fn evictable_filter() -> &'static str {
        "is_pinned = 0 AND remind_at IS NULL AND id NOT IN (SELECT clip_id FROM clip_collections \
         JOIN collections ON collections.id = clip_collections.collection_id \
         WHERE collections.pin_hash IS NOT NULL OR collections.session = 1)"
    }

    pub fn clear_unpinned(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let filter = Self::evictable_filter();

        // Collect image paths of evictable entries so we can delete orphaned PNGs from media dir.
        // Favorites and locked-collection items are never cleared.
        let image_paths: Vec<String> = {
            let mut stmt = conn
                .prepare(&format!("SELECT image_path FROM entries WHERE {filter} AND image_path IS NOT NULL"))
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            rows.filter_map(|r| r.ok()).collect()
        };

        for p in image_paths {
            let _ = fs::remove_file(p);
        }

        conn.execute(&format!("DELETE FROM entries WHERE {filter}"), [])
            .map_err(|e| e.to_string())?;

        Ok(())
    }

    /// Which clips are past their time: those of a type with a limit of its own by that, all others by the general one.
    fn too_old(limits: &Limits) -> String {
        let own: String = KINDS.iter().filter_map(|k| limits.kinds.get(*k).map(|d| format!("WHEN '{k}' THEN {d} "))).collect();
        let days = if own.is_empty() { limits.days.to_string() } else { format!("(CASE content_type {own}ELSE {} END)", limits.days) };
        format!("({days} > 0 AND created_at < datetime('now', 'localtime', '-' || {days} || ' days'))")
    }
    /// How many clips these limits would remove right now.
    pub fn would_trim(&self, limits: &Limits) -> Result<u64, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let filter = Self::evictable_filter();
        let (old, max_entries) = (Self::too_old(limits), limits.clips);
        let over = if max_entries > 0 { format!("id NOT IN (SELECT id FROM (SELECT id FROM entries WHERE {filter} ORDER BY created_at DESC LIMIT {max_entries}))") } else { "0".into() };
        conn.query_row(&format!("SELECT COUNT(*) FROM entries WHERE {filter} AND ({old} OR {over})"), [], |r| r.get(0)).map_err(|e| e.to_string())
    }
    /// Bytes on disk: pictures, text and code, formatted text, everything else.
    pub fn usage(&self) -> Result<[u64; 4], String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut v = [0u64; 4];
        let mut q = conn.prepare("SELECT content_type, image_path, COALESCE(LENGTH(CAST(text_content AS BLOB)), 0) + COALESCE(LENGTH(CAST(html_content AS BLOB)), 0) + COALESCE(LENGTH(CAST(rtf_content AS BLOB)), 0) FROM entries").map_err(|e| e.to_string())?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)?))).map_err(|e| e.to_string())?;
        for (kind, picture, text) in rows.flatten() {
            let file = picture.and_then(|p| fs::metadata(p).ok()).map_or(0, |m| m.len());
            v[match &*kind { "image" => 0, "text" | "code" => 1, "rich_text" => 2, _ => 3 }] += file + text.max(0) as u64;
        }
        Ok(v)
    }
    pub fn trim_history(&self, limits: &Limits) -> Result<(), String> {
        let max_entries = limits.clips;
        let _ = self.cleanup_expired_entries();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        // Favorites and locked-collection items are exempt from every trim path.
        let filter = Self::evictable_filter();

        // 1. Delete what is past its time
        if limits.days > 0 || limits.kinds.values().any(|d| *d > 0) {
            let old = Self::too_old(limits);
            if let Ok(mut stmt) = conn.prepare(&format!("SELECT image_path FROM entries WHERE {filter} AND {old}")) {
                if let Ok(rows) = stmt.query_map([], |row| row.get::<_, Option<String>>(0)) {
                    for path in rows.flatten().flatten() {
                        let _ = fs::remove_file(path);
                    }
                }
            }

            let n = conn.execute(&format!("DELETE FROM entries WHERE {filter} AND {old}"), [])
            .map_err(|e| e.to_string())?;
            if n > 0 { TRIM_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
        }

        // 2. Enforce max_entries count limit (keep youngest evictable entries;
        // favorites and locked-collection items don't count toward the cap)
        if max_entries > 0 {
            if let Ok(mut stmt) = conn.prepare(
                &format!("SELECT image_path FROM entries WHERE {filter} AND id NOT IN (
                    SELECT id FROM (
                        SELECT id FROM entries WHERE {filter} ORDER BY created_at DESC LIMIT ?1
                    )
                )"),
            ) {
                if let Ok(rows) = stmt.query_map(params![max_entries], |row| row.get::<_, Option<String>>(0)) {
                    for path in rows.flatten().flatten() {
                        let _ = fs::remove_file(path);
                    }
                }
            }

            let n = conn.execute(
                &format!("DELETE FROM entries WHERE {filter} AND id NOT IN (
                    SELECT id FROM (
                        SELECT id FROM entries WHERE {filter} ORDER BY created_at DESC LIMIT ?1
                    )
                )"),
                params![max_entries],
            )
            .map_err(|e| e.to_string())?;
            if n > 0 { TRIM_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
        }

        Ok(())
    }

    pub fn get_stats(&self) -> Result<DbStats, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        let total_items: u64 = conn
            .query_row("SELECT COUNT(*) FROM entries", [], |row| row.get(0))
            .unwrap_or(0);

        let pinned_count: u64 = conn
            .query_row("SELECT COUNT(*) FROM entries WHERE is_pinned = 1", [], |row| row.get(0))
            .unwrap_or(0);

        let get_count = |ctype: &str| -> u64 {
            conn.query_row(
                "SELECT COUNT(*) FROM entries WHERE content_type = ?1",
                params![ctype],
                |row| row.get(0),
            )
            .unwrap_or(0)
        };

        let db_size_bytes = fs::metadata(&self.db_path)
            .map(|m| m.len())
            .unwrap_or(0);

        Ok(DbStats {
            total_items,
            db_size_bytes,
            text_count: get_count("text"),
            code_count: get_count("code"),
            rich_text_count: get_count("rich_text"),
            image_count: get_count("image"),
            file_count: get_count("file"),
            link_count: get_count("link"),
            email_count: get_count("email"),
            color_count: get_count("color"),
            pinned_count,
        })
    }
}

#[cfg(test)]
#[path = "db_content_search_tests.rs"]
mod content_search_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_trim_history_max_entries_and_retention() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("carbon_test_{}", ts));
        let db_path = temp_dir.join("test.db");
        let db = DbState::new(db_path).unwrap();

        // Insert 10 items
        for i in 1..=10 {
            let mut item = ClipItem {
                id: format!("item-{}", i),
                content_type: "text".to_string(),
                title: format!("Title {}", i),
                text_content: Some(format!("Content {}", i)),
                rtf_content: None,
                html_content: None,
                image_path: None,
                image_width: None,
                image_height: None,
                file_paths: None,
                is_video: false,
                file_size: 0,
                is_pinned: i == 1, // Pin the first item
                source_app: None,
                created_at: String::new(),
                updated_at: String::new(),
                qr_content: None,
                is_sensitive: false,
                expires_at: None,
                ocr_text: None,
                name: None,
            };
            db.insert_entry(&mut item).unwrap();
        }

        // Trim with max_entries = 5
        db.trim_history(&Limits::new(0, 5)).unwrap();

        let remaining = db.get_all_entries(None, None, false, None).unwrap();
        // Pinned item (item-1) + 5 youngest unpinned items = 6 total
        assert!(remaining.iter().any(|i| i.id == "item-1" && i.is_pinned));
        assert_eq!(remaining.len(), 6);

        // Test retention days: create a dummy image and an old entry
        let dummy_img_path = temp_dir.join("test_img.png");
        fs::write(&dummy_img_path, b"fake png bytes").unwrap();
        assert!(dummy_img_path.exists());

        let mut old_item = ClipItem {
            id: "old-item".to_string(),
            content_type: "image".to_string(),
            title: "Old Image".to_string(),
            text_content: None,
            rtf_content: None,
            html_content: None,
            image_path: Some(dummy_img_path.to_string_lossy().to_string()),
            image_width: Some(100),
            image_height: Some(100),
            file_paths: None,
            is_video: false,
            file_size: 14,
            is_pinned: false,
            source_app: None,
            created_at: "2020-01-01 00:00:00".to_string(),
            updated_at: "2020-01-01 00:00:00".to_string(),
            qr_content: None,
            is_sensitive: false,
            expires_at: None,
            ocr_text: None,
            name: None,
        };
        db.insert_entry(&mut old_item).unwrap();
        // Overwrite created_at to old date in database
        {
            let conn = db.conn.lock().unwrap();
            conn.execute("UPDATE entries SET created_at = '2020-01-01 00:00:00' WHERE id = 'old-item'", []).unwrap();
        }

        // Trim with retention_days = 30
        db.trim_history(&Limits::new(30, 0)).unwrap();

        // Check that old item was deleted from DB and dummy image file was removed from disk
        let after_retention = db.get_all_entries(None, None, false, None).unwrap();
        assert!(!after_retention.iter().any(|i| i.id == "old-item"));
        assert!(!dummy_img_path.exists());

        // Clean up
        let _ = fs::remove_dir_all(temp_dir);
    }

    #[test]
    fn test_retention_and_clear_keep_locked_and_pinned() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("carbon_retain_test_{}", ts));
        let db_path = temp_dir.join("test.db");
        let db = DbState::new(db_path).unwrap();

        let mk_item = |id: &str, pinned: bool| ClipItem {
            id: id.to_string(),
            content_type: "text".to_string(),
            title: id.to_string(),
            text_content: Some(id.to_string()),
            rtf_content: None,
            html_content: None,
            image_path: None,
            image_width: None,
            image_height: None,
            file_paths: None,
            is_video: false,
            file_size: 1,
            is_pinned: pinned,
            source_app: None,
            created_at: String::new(),
            updated_at: String::new(),
            qr_content: None,
            is_sensitive: false,
            expires_at: None,
            ocr_text: None,
            name: None,
        };

        // Locked collection + open collection, one old clip in each, plus a
        // plain old clip and an old favorite.
        let locked = db.create_collection("vault".to_string(), None, None).unwrap();
        db.set_collection_pin(&locked.id, "1234").unwrap();
        // Collection ids derive from the clock, so separate the two creates.
        std::thread::sleep(std::time::Duration::from_millis(2));
        let open = db.create_collection("group".to_string(), None, None).unwrap();

        for (id, pinned) in [("plain-old", false), ("fav-old", true), ("locked-old", false), ("open-old", false)] {
            let mut item = mk_item(id, pinned);
            db.insert_entry(&mut item).unwrap();
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "UPDATE entries SET created_at = '2020-01-01 00:00:00' WHERE id = ?1",
                params![id],
            ).unwrap();
            drop(conn);
        }
        db.add_clip_to_collection("locked-old", &locked.id).unwrap();
        db.add_clip_to_collection("open-old", &open.id).unwrap();

        // Main queries hide locked-collection items, so collect them via the
        // locked collection itself.
        let all_ids = || {
            let mut ids: Vec<String> = db.get_all_entries(None, None, false, None).unwrap()
                .iter().map(|i| i.id.clone()).collect();
            ids.extend(db.get_all_entries(None, None, false, Some(&locked.id)).unwrap()
                .iter().map(|i| i.id.clone()));
            ids
        };

        // Retention expiry: favorites + locked survive, open + plain are deleted.
        db.trim_history(&Limits::new(30, 0)).unwrap();
        let ids = all_ids();
        assert!(ids.contains(&"fav-old".to_string()), "favorite must survive retention");
        assert!(ids.contains(&"locked-old".to_string()), "locked-collection item must survive retention");
        assert!(!ids.contains(&"plain-old".to_string()), "plain old item must expire");
        assert!(!ids.contains(&"open-old".to_string()), "open-collection item expires like normal history");

        // Clear history: same exemptions.
        for id in ["plain-new", "locked-new"] {
            let mut item = mk_item(id, false);
            db.insert_entry(&mut item).unwrap();
        }
        db.add_clip_to_collection("locked-new", &locked.id).unwrap();
        db.clear_unpinned().unwrap();
        let ids = all_ids();
        assert!(!ids.contains(&"plain-new".to_string()), "clear must delete plain items");
        assert!(ids.contains(&"locked-new".to_string()), "clear must keep locked-collection items");
        assert!(ids.contains(&"fav-old".to_string()), "clear must keep favorites");

        // Max-entries cap: locked items don't count and are never trimmed.
        for i in 0..4 {
            let mut item = mk_item(&format!("bulk-{i}"), false);
            db.insert_entry(&mut item).unwrap();
        }
        db.trim_history(&Limits::new(0, 2)).unwrap();
        let ids = all_ids();
        assert!(ids.contains(&"locked-old".to_string()));
        assert!(ids.contains(&"locked-new".to_string()));
        assert!(ids.contains(&"fav-old".to_string()));

        let _ = fs::remove_dir_all(temp_dir);
    }

    #[test]
    fn test_duplicate_collapsing() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("carbon_dup_test_{}", ts));
        let db_path = temp_dir.join("test.db");
        let db = DbState::new(db_path).unwrap();

        // 1. Insert a pinned text item
        let mut item1 = ClipItem {
            id: "url-1".to_string(),
            content_type: "link".to_string(),
            title: "https://example.com".to_string(),
            text_content: Some("https://example.com".to_string()),
            rtf_content: None,
            html_content: None,
            image_path: None,
            image_width: None,
            image_height: None,
            file_paths: None,
            is_video: false,
            file_size: 19,
            is_pinned: true, // Pinned!
            source_app: Some("chrome.exe".to_string()),
            created_at: "2026-01-01 10:00:00".to_string(),
            updated_at: "2026-01-01 10:00:00".to_string(),
            qr_content: None,
            is_sensitive: false,
            expires_at: None,
            ocr_text: None,
            name: None,
        };
        db.insert_entry(&mut item1).unwrap();

        // 2. Simulate re-copying the exact same URL
        let new_copy = ClipItem {
            id: "url-new".to_string(),
            content_type: "link".to_string(),
            title: "https://example.com".to_string(),
            text_content: Some("https://example.com".to_string()),
            rtf_content: None,
            html_content: None,
            image_path: None,
            image_width: None,
            image_height: None,
            file_paths: None,
            is_video: false,
            file_size: 19,
            is_pinned: false,
            source_app: Some("chrome.exe".to_string()),
            created_at: String::new(),
            updated_at: String::new(),
            qr_content: None,
            is_sensitive: false,
            expires_at: None,
            ocr_text: None,
            name: None,
        };

        let bumped = db.find_and_bump_duplicate(&new_copy).unwrap();
        assert!(bumped.is_some());
        let bumped_item = bumped.unwrap();
        assert_eq!(bumped_item.id, "url-1");
        assert_eq!(bumped_item.is_pinned, true); // Pin status preserved!

        // Total count remains 1, no duplicate row
        let all = db.get_all_entries(None, None, false, None).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, "url-1");
        assert_eq!(all[0].is_pinned, true);

        let _ = fs::remove_dir_all(temp_dir);
    }

    #[test]
    fn test_bulk_delete_and_pin() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("carbon_bulk_test_{}", ts));
        let db_path = temp_dir.join("test.db");
        let db = DbState::new(db_path).unwrap();

        for i in 1..=4 {
            let mut item = ClipItem {
                id: format!("item-{}", i),
                content_type: "text".to_string(),
                title: format!("Title {}", i),
                text_content: Some(format!("Content {}", i)),
                rtf_content: None,
                html_content: None,
                image_path: None,
                image_width: None,
                image_height: None,
                file_paths: None,
                is_video: false,
                file_size: 0,
                is_pinned: false,
                source_app: None,
                created_at: String::new(),
                updated_at: String::new(),
                qr_content: None,
                is_sensitive: false,
                expires_at: None,
                ocr_text: None,
                name: None,
            };
            db.insert_entry(&mut item).unwrap();
        }

        // Bulk pin item-2 and item-3
        db.bulk_pin_entries(&["item-2".to_string(), "item-3".to_string()], true).unwrap();
        let all = db.get_all_entries(None, None, false, None).unwrap();
        assert!(all.iter().find(|i| i.id == "item-2").unwrap().is_pinned);
        assert!(all.iter().find(|i| i.id == "item-3").unwrap().is_pinned);
        assert!(!all.iter().find(|i| i.id == "item-1").unwrap().is_pinned);

        // Bulk delete item-1 and item-2
        db.bulk_delete_entries(&["item-1".to_string(), "item-2".to_string()]).unwrap();
        let remaining = db.get_all_entries(None, None, false, None).unwrap();
        assert_eq!(remaining.len(), 2);
        assert!(remaining.iter().any(|i| i.id == "item-3"));
        assert!(remaining.iter().any(|i| i.id == "item-4"));

        let _ = fs::remove_dir_all(temp_dir);
    }

    #[test]
    fn test_export_and_import_backup() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("carbon_export_test_{}", ts));
        let db_path = temp_dir.join("test.db");
        let media_dir = temp_dir.join("media");
        fs::create_dir_all(&media_dir).unwrap();

        let db = DbState::new(db_path).unwrap();

        let dummy_img = media_dir.join("img_1.png");
        fs::write(&dummy_img, b"fake_png_data").unwrap();

        let mut item1 = ClipItem {
            id: "1".to_string(),
            content_type: "image".to_string(),
            title: "Image 1".to_string(),
            text_content: None,
            rtf_content: None,
            html_content: None,
            image_path: Some(dummy_img.to_string_lossy().to_string()),
            image_width: Some(50),
            image_height: Some(50),
            file_paths: None,
            is_video: false,
            file_size: 13,
            is_pinned: true,
            source_app: None,
            created_at: "2026-08-15 12:00:00".to_string(),
            updated_at: "2026-08-15 12:00:00".to_string(),
            qr_content: None,
            is_sensitive: false,
            expires_at: None,
            ocr_text: None,
            name: None,
        };
        db.insert_entry(&mut item1).unwrap();

        // Export
        let backup = db.export_backup().unwrap();
        assert_eq!(backup.total_items, 1);
        assert!(backup.entries[0].image_base64.is_some());

        // Clear DB
        db.bulk_delete_entries(&["1".to_string()]).unwrap();
        assert_eq!(db.get_all_entries(None, None, false, None).unwrap().len(), 0);

        // Import into clean DB
        let restore_media = temp_dir.join("restored_media");
        let result = db.import_backup(backup, &restore_media).unwrap();
        assert_eq!(result.imported_count, 1);

        let restored = db.get_all_entries(None, None, false, None).unwrap();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].id, "1");
        assert_eq!(restored[0].is_pinned, true);

        let _ = fs::remove_dir_all(temp_dir);
    }

    #[test]
    fn an_older_history_is_copied_before_it_changes() {
        let dir = std::env::temp_dir().join(format!("carbon-older-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, copy) = (dir.join("carbon_history.db"), dir.join("carbon_history before 0.2.db"));
        drop(DbState::new(file.clone()).unwrap());
        assert!(!copy.exists(), "a new history needs none");
        let c = Connection::open(&file).unwrap();
        c.execute_batch("INSERT INTO entries (id, content_type, title, text_content, file_size) VALUES ('a', 'text', 'old words', 'old words', 9); ALTER TABLE entries DROP COLUMN remind_at;").unwrap();
        drop(c);
        assert_eq!(DbState::new(file.clone()).unwrap().get_entry_by_id("a").unwrap().unwrap().text_content.as_deref(), Some("old words"));
        let had = |sql: &str| Connection::open(&copy).unwrap().query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!((had("SELECT count(*) FROM entries WHERE text_content = 'old words'"), had("SELECT count(*) FROM pragma_table_info('entries') WHERE name = 'remind_at'")), (1, 0));
        let made = std::fs::metadata(&copy).unwrap().modified().unwrap();
        drop(DbState::new(file).unwrap());
        assert_eq!(std::fs::metadata(&copy).unwrap().modified().unwrap(), made, "once only");
        std::fs::remove_dir_all(dir).ok();
    }
    #[test]
    fn an_edited_color_is_one_only_while_it_reads_as_one() {
        let dir = std::env::temp_dir().join(format!("carbon-kind-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = DbState::new(dir.join("k.db")).unwrap();
        db.conn.lock().unwrap().execute("INSERT INTO entries (id, content_type, title, text_content, file_size) VALUES ('c', 'color', '#3366ff', '#3366ff', 7)", []).unwrap();
        for (text, want) in [("#ff0000", "color"), ("red, more or less", "text")] { db.update_entry_text("c", text).unwrap(); assert_eq!(db.get_entry_by_id("c").unwrap().unwrap().content_type, want); }
        drop(db);
        std::fs::remove_dir_all(dir).ok();
    }
    #[test]
    fn test_append_to_clip() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("carbon_append_test_{}", ts));
        let db_path = temp_dir.join("test.db");
        let db = DbState::new(db_path).unwrap();

        let mut item = ClipItem {
            id: "merge-1".to_string(),
            content_type: "text".to_string(),
            title: "Line 1".to_string(),
            text_content: Some("Line 1".to_string()),
            rtf_content: None,
            html_content: None,
            image_path: None,
            image_width: None,
            image_height: None,
            file_paths: None,
            is_video: false,
            file_size: 6,
            is_pinned: false,
            source_app: None,
            created_at: String::new(),
            updated_at: String::new(),
            qr_content: None,
            is_sensitive: false,
            expires_at: None,
            ocr_text: None,
            name: None,
        };
        db.insert_entry(&mut item).unwrap();

        // Formatted words stay formatted until something is added to them.
        db.conn.lock().unwrap().execute("UPDATE entries SET content_type = 'rich_text', html_content = '<b>Line 1</b>' WHERE id = 'merge-1'", []).unwrap();
        assert!(db.append_to_clip("merge-1", "Line 1").unwrap().html_content.is_some());
        let mut later = ClipItem { id: "later".into(), text_content: Some("Later".into()), ..item.clone() };
        db.insert_entry(&mut later).unwrap();
        // Two changes within a second still have an order: what was touched last comes first.
        for id in ["merge-1", "later", "merge-1"] { std::thread::sleep(std::time::Duration::from_millis(3)); db.bump_entry(id).unwrap(); assert_eq!(db.get_overlay_entries(10).unwrap()[0].id, id); }
        let repeated = db.append_to_clip("merge-1", "Line 1").unwrap();
        assert_eq!(repeated.text_content.as_deref(), Some("Line 1"));
        let merged = db.append_to_clip("merge-1", "Line 2").unwrap();
        assert_eq!(merged.text_content, Some("Line 1\nLine 2".to_string()));
        assert_eq!((merged.content_type.as_str(), merged.html_content), ("text", None));

        // A delayed re-copy of either constituent or the whole merged clip
        // must leave the capture intact, including multiline blocks.
        for repeated in ["Line 1", "Line 2", "Line 1\nLine 2", ""] {
            let clip = db.append_to_clip("merge-1", repeated).unwrap();
            assert_eq!(clip.text_content.as_deref(), Some("Line 1\nLine 2"));
        }
        let partial = db.append_to_clip("merge-1", "Line").unwrap();
        assert_eq!(partial.text_content.as_deref(), Some("Line 1\nLine 2\nLine"));

        // Saved edits must discard formats containing the original payload.
        let mut rich = item.clone();
        rich.id = "rich-edit".to_string();
        rich.content_type = "rich_text".to_string();
        rich.html_content = Some("<b>old text</b>".to_string());
        rich.rtf_content = Some("old rtf".to_string());
        db.insert_entry(&mut rich).unwrap();
        db.update_entry_text("rich-edit", "edited \u{1f600}").unwrap();
        let edited = db.get_entry_by_id("rich-edit").unwrap().unwrap();
        assert_eq!(edited.file_size, "edited \u{1f600}".len() as u64);
        assert_eq!(edited.content_type, "text");
        assert!(edited.html_content.is_none());
        assert!(edited.rtf_content.is_none());
        assert_eq!(edited.text_content.as_deref(), Some("edited \u{1f600}"));

        let _ = fs::remove_dir_all(temp_dir);
    }

    #[test]
    fn test_collections_and_pin_lock() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("carbon_col_test_{}", ts));
        let db_path = temp_dir.join("test.db");
        let db = DbState::new(db_path).unwrap();

        // 1. Create a collection
        let col = db.create_collection("Work Vault".to_string(), None, None).unwrap();
        assert_eq!(col.name, "Work Vault");
        assert_eq!(col.is_locked, false);

        // 2. Insert two clips and add to collection
        for i in 1..=2 {
            let mut item = ClipItem {
                id: format!("clip-{}", i),
                content_type: "text".to_string(),
                title: format!("Doc {}", i),
                text_content: Some(format!("Content {}", i)),
                rtf_content: None,
                html_content: None,
                image_path: None,
                image_width: None,
                image_height: None,
                file_paths: None,
                is_video: false,
                file_size: 10,
                is_pinned: false,
                source_app: None,
                created_at: String::new(),
                updated_at: String::new(),
                qr_content: None,
                is_sensitive: false,
                expires_at: None,
                ocr_text: None,
                name: None,
            };
            db.insert_entry(&mut item).unwrap();
        }

        db.add_clips_to_collection(&["clip-1".to_string(), "clip-2".to_string()], &col.id).unwrap();

        let in_col = db.get_all_entries(None, None, false, Some(&col.id)).unwrap();
        assert_eq!(in_col.len(), 2);

        let list = db.list_collections().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].item_count, 2);

        // 3. Test PIN lock & Recovery code generation
        let recovery_code = db.set_collection_pin(&col.id, "1234").unwrap();
        assert!(!recovery_code.is_empty());
        let updated_list = db.list_collections().unwrap();
        assert_eq!(updated_list[0].is_locked, true);

        // Verify correct PIN
        assert_eq!(db.verify_collection_pin(&col.id, "1234").unwrap(), true);
        // Verify wrong PIN
        assert_eq!(db.verify_collection_pin(&col.id, "9999").unwrap(), false);

        // Verify Recovery Code (works with / without dashes, case-insensitive)
        assert_eq!(db.verify_collection_recovery_code(&col.id, &recovery_code).unwrap(), true);
        assert_eq!(db.verify_collection_recovery_code(&col.id, &recovery_code.to_lowercase()).unwrap(), true);
        assert_eq!(db.verify_collection_recovery_code(&col.id, &recovery_code.replace("-", "")).unwrap(), true);
        assert_eq!(db.verify_collection_recovery_code(&col.id, "WRONG-CODE-1234-5678").unwrap(), false);

        // Test Reset with Recovery Code
        let new_recovery_code = db.reset_collection_passcode(&col.id, &recovery_code, "5678").unwrap();
        assert!(!new_recovery_code.is_empty());
        assert_eq!(db.verify_collection_pin(&col.id, "5678").unwrap(), true);
        assert_eq!(db.verify_collection_pin(&col.id, "1234").unwrap(), false);
        assert_eq!(db.verify_collection_recovery_code(&col.id, &new_recovery_code).unwrap(), true);

        // Locked items are hidden from main and overlay
        let main_locked = db.get_all_entries(None, None, false, None).unwrap();
        assert_eq!(main_locked.len(), 0);
        let overlay_locked = db.get_overlay_entries(10).unwrap();
        assert_eq!(overlay_locked.len(), 0);

        // Test Update Collection Color
        db.update_collection_color(&col.id, Some("#3B82F6".to_string())).unwrap();
        let list_after_color = db.list_collections().unwrap();
        assert_eq!(list_after_color[0].color, Some("#3B82F6".to_string()));

        // 4. Remove a clip from collection
        db.remove_clip_from_collection("clip-1", &col.id).unwrap();
        let after_removal = db.get_all_entries(None, None, false, Some(&col.id)).unwrap();
        assert_eq!(after_removal.len(), 1);
        assert_eq!(after_removal[0].id, "clip-2");
        // Clip-1 is now visible on main (not in locked collection); clip-2 is still in locked collection and hidden
        let all = db.get_all_entries(None, None, false, None).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, "clip-1");

        // 5. Delete collection (without deleting clips)
        db.delete_collection(&col.id, false).unwrap();
        let final_cols = db.list_collections().unwrap();
        assert_eq!(final_cols.len(), 0);
        let final_all = db.get_all_entries(None, None, false, None).unwrap();
        assert_eq!(final_all.len(), 2); // Clips untouched!

        let _ = fs::remove_dir_all(temp_dir);
    }

    #[test]
    fn test_repair_glint_image_entries_converts_glint_and_keeps_explorer_files() {
        let temp_dir = std::env::temp_dir().join(format!(
            "carbon_glint_repair_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let glint_dir = temp_dir.join("com.glint.app").join("attachments");
        let pictures_dir = temp_dir.join("Pictures");
        let media_dir = temp_dir.join("media");
        fs::create_dir_all(&glint_dir).unwrap();
        fs::create_dir_all(&pictures_dir).unwrap();

        let glint_png = glint_dir.join("glint-old-123.png");
        let explorer_png = pictures_dir.join("photo.png");
        let sample: image::ImageBuffer<image::Rgba<u8>, Vec<u8>> =
            image::ImageBuffer::from_pixel(20, 14, image::Rgba([90, 60, 220, 255]));
        sample.save(&glint_png).unwrap();
        sample.save(&explorer_png).unwrap();

        let db = DbState::new(temp_dir.join("test.db")).unwrap();
        let mut glint_item = ClipItem {
            id: "glint-legacy-1".into(),
            content_type: "file".into(),
            title: "glint-old-123.png".into(),
            text_content: Some(glint_png.to_string_lossy().to_string()),
            rtf_content: None,
            html_content: None,
            image_path: None,
            image_width: None,
            image_height: None,
            file_paths: Some(serde_json::to_string(&vec![glint_png.to_string_lossy().to_string()]).unwrap()),
            is_video: false,
            file_size: 123,
            is_pinned: true,
            source_app: Some("GOAT (Nightly).exe".into()),
            created_at: String::new(),
            updated_at: String::new(),
            qr_content: None,
            is_sensitive: false,
            expires_at: None,
            ocr_text: None,
            name: None,
        };
        let mut explorer_item = ClipItem {
            id: "explorer-photo-1".into(),
            content_type: "file".into(),
            title: "photo.png".into(),
            text_content: Some(explorer_png.to_string_lossy().to_string()),
            rtf_content: None,
            html_content: None,
            image_path: None,
            image_width: None,
            image_height: None,
            file_paths: Some(serde_json::to_string(&vec![explorer_png.to_string_lossy().to_string()]).unwrap()),
            is_video: false,
            file_size: 123,
            is_pinned: false,
            source_app: Some("explorer.exe".into()),
            created_at: String::new(),
            updated_at: String::new(),
            qr_content: None,
            is_sensitive: false,
            expires_at: None,
            ocr_text: None,
            name: None,
        };
        db.insert_entry(&mut glint_item).unwrap();
        db.insert_entry(&mut explorer_item).unwrap();

        let converted = db.repair_glint_image_entries(&media_dir, 10).unwrap();
        assert_eq!(converted, 1);
        // Second run is idempotent (0 rows converted)
        assert_eq!(db.repair_glint_image_entries(&media_dir, 10).unwrap(), 0);

        let updated_glint = db.get_entry_by_id("glint-legacy-1").unwrap().unwrap();
        assert_eq!(updated_glint.content_type, "image");
        assert_eq!(updated_glint.title, "Image");
        assert_eq!(updated_glint.image_width, Some(20));
        assert_eq!(updated_glint.image_height, Some(14));
        assert!(updated_glint.is_pinned);
        assert!(updated_glint.file_paths.is_none());
        assert!(std::path::Path::new(updated_glint.image_path.as_deref().unwrap()).is_file());

        let untouched_explorer = db.get_entry_by_id("explorer-photo-1").unwrap().unwrap();
        assert_eq!(untouched_explorer.content_type, "file");
        assert!(untouched_explorer.file_paths.is_some());

        let _ = fs::remove_dir_all(temp_dir);
    }

    #[test]
    fn test_refresh_titles_reclassifies_false_positive_code_and_links() {
        let temp_dir = std::env::temp_dir().join(format!(
            "carbon_reclassify_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&temp_dir).unwrap();
        let db = DbState::new(temp_dir.join("test.db")).unwrap();

        let make = |id: &str, content_type: &str, text: &str, app: Option<&str>| ClipItem {
            id: id.into(),
            content_type: content_type.into(),
            title: text.into(),
            text_content: Some(text.into()),
            rtf_content: None,
            html_content: None,
            image_path: None,
            image_width: None,
            image_height: None,
            file_paths: None,
            is_video: false,
            file_size: text.len() as u64,
            is_pinned: false,
            source_app: app.map(|s| s.to_string()),
            created_at: String::new(),
            updated_at: String::new(),
            qr_content: None,
            is_sensitive: false,
            expires_at: None,
            ocr_text: None,
            name: None,
        };

        let mut c1 = make("fp-phrase", "code", "Please do so", Some("Monocode Gpui.exe"));
        let mut c2 = make("fp-banner", "code", "=== VERSIONS === GOAT", Some("Monocode Gpui.exe"));
        let mut c3 = make("fp-link", "link", "package.json", None);
        let mut c4 = make("real-code", "code", "const x: number = 42;", Some("Code.exe"));
        let mut c5 = make("real-link", "link", "https://github.com/berkaygkc/yabbistir", None);

        for item in [&mut c1, &mut c2, &mut c3, &mut c4, &mut c5] {
            db.insert_entry(item).unwrap();
        }

        db.refresh_titles().unwrap();

        assert_eq!(db.get_entry_by_id("fp-phrase").unwrap().unwrap().content_type, "text");
        assert_eq!(db.get_entry_by_id("fp-banner").unwrap().unwrap().content_type, "text");
        assert_eq!(db.get_entry_by_id("fp-link").unwrap().unwrap().content_type, "text");
        assert_eq!(db.get_entry_by_id("real-code").unwrap().unwrap().content_type, "code");
        assert_eq!(db.get_entry_by_id("real-link").unwrap().unwrap().content_type, "link");

        let _ = fs::remove_dir_all(temp_dir);
    }

    #[test]
    fn startup_backfills_missing_fts_rows_and_preserves_rich_type_without_reading_html() {
        let (db, dir) = fresh("startup_mig");
        let path = dir.join("test.db");
        put(&db, "legacy", "code", "Please do so");
        let mut rich = ClipItem {
            id: "rich1".into(), content_type: "rich_text".into(), title: "Styled".into(),
            text_content: Some("Please do so".into()), html_content: Some("<b>Please do so</b>".into()),
            ..Default::default()
        };
        db.insert_entry(&mut rich).unwrap();
        db.conn.lock().unwrap().execute("DELETE FROM entries_fts WHERE id = 'legacy'", []).unwrap();
        drop(db);

        let db = DbState::new(path).unwrap();
        assert_eq!(db.get_entry_by_id("legacy").unwrap().unwrap().content_type, "text");
        assert_eq!(db.get_entry_by_id("rich1").unwrap().unwrap().content_type, "rich_text");
        let fts_hits: i64 = db.conn.lock().unwrap()
            .query_row("SELECT COUNT(*) FROM entries_fts WHERE id = 'legacy'", [], |r| r.get(0)).unwrap();
        assert_eq!(fts_hits, 1, "missing FTS row must be backfilled via rowid on open");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn library_and_overlay_queries_skip_rtf_and_non_rich_html() {
        let (db, dir) = fresh("list_cols");
        let mut plain = ClipItem {
            id: "p".into(), content_type: "text".into(), title: "Plain".into(),
            text_content: Some("hello".into()), rtf_content: Some("{\\rtf1 huge}".into()),
            html_content: Some("<b>ignored for text</b>".into()), ..Default::default()
        };
        db.insert_entry(&mut plain).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let mut rich = ClipItem {
            id: "r".into(), content_type: "rich_text".into(), title: "Rich".into(),
            text_content: Some("styled".into()), rtf_content: Some("{\\rtf1 rich}".into()),
            html_content: Some("<p>keep me</p>".into()), ..Default::default()
        };
        db.insert_entry(&mut rich).unwrap();
        db.came_from("p", "https://example.com/a", None).unwrap();

        let over = db.get_overlay_entries(50).unwrap();
        assert_eq!(over[0].id, "r");
        assert_eq!(over[0].rtf_content, None);
        assert_eq!(over[0].html_content.as_deref(), Some("<p>keep me</p>"));
        assert_eq!(over[1].id, "p");
        assert_eq!(over[1].rtf_content, None);
        assert_eq!(over[1].html_content, None);

        let lib = db.get_library_entries(None).unwrap();
        assert_eq!(lib.len(), 2);
        assert_eq!(lib[0].html_content.as_deref(), Some("<p>keep me</p>"));
        assert_eq!(lib[1].html_content, None);
        // Full get_all_entries (used by backup export) still preserves RTF.
        let full = db.get_all_entries(None, None, false, None).unwrap();
        assert_eq!(full[0].rtf_content.as_deref(), Some("{\\rtf1 rich}"));
        assert!(db.is_newest_unlocked("r"));
        assert!(!db.is_newest_unlocked("p"));
        assert_eq!(db.page_of("p").as_deref(), Some("https://example.com/a"));
        assert_eq!(db.page_of("r"), None);
        let _ = fs::remove_dir_all(dir);
    }

    // ---- Names, undo, a time of its own for a type ----

    pub(super) fn fresh(name: &str) -> (DbState, PathBuf) {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("carbon_{name}_{n}"));
        fs::create_dir_all(dir.join("media")).unwrap();
        (DbState::new(dir.join("test.db")).unwrap(), dir)
    }
    fn put(db: &DbState, id: &str, kind: &str, text: &str) {
        db.insert_entry(&mut ClipItem { id: id.into(), content_type: kind.into(), title: text.into(), text_content: Some(text.into()), ..Default::default() }).unwrap();
    }
    fn aged(db: &DbState, id: &str, days: u32) {
        let when = (chrono::Local::now() - chrono::Duration::days(days.into())).format("%Y-%m-%d %H:%M:%S").to_string();
        db.conn.lock().unwrap().execute("UPDATE entries SET created_at = ?1, updated_at = ?1 WHERE id = ?2", params![when, id]).unwrap();
    }
    fn there(db: &DbState) -> Vec<String> { let mut v: Vec<_> = db.get_all_entries(None, None, false, None).unwrap().into_iter().map(|c| c.id).collect(); v.sort(); v }

    #[test]
    fn a_name_stays_with_its_clip() {
        let (db, dir) = fresh("name");
        put(&db, "a", "text", "some words");
        db.rename_entry("a", Some("  Invoice for May ")).unwrap();
        db.refresh_titles().unwrap();
        db.update_entry_text("a", "other words").unwrap();
        let c = db.get_entry_by_id("a").unwrap().unwrap();
        assert_eq!((c.name.as_deref(), c.text_content.as_deref()), (Some("Invoice for May"), Some("other words")));
        // Copied again it is the same clip, and keeps its name.
        let again = ClipItem { id: "b".into(), content_type: "text".into(), text_content: Some("other words".into()), ..Default::default() };
        assert_eq!(db.find_and_bump_duplicate(&again).unwrap().unwrap().name.as_deref(), Some("Invoice for May"));
        let all = db.get_all_entries(None, None, false, None).unwrap();
        assert_eq!((all.len(), all[0].name.as_deref()), (1, Some("Invoice for May")));
        // Through a backup and back, also over the same clip without a name.
        let id = all[0].id.clone();
        let backup = db.export_backup().unwrap();
        let mut plain = db.export_backup().unwrap();
        plain.entries[0].name = None;
        db.import_backup(plain, &dir.join("media")).unwrap();
        assert_eq!(db.get_entry_by_id(&id).unwrap().unwrap().name.as_deref(), Some("Invoice for May"), "an older backup doesn't take a name away");
        db.bulk_delete_entries(&[id.clone()]).unwrap();
        db.import_backup(backup, &dir.join("media")).unwrap();
        assert_eq!(db.get_entry_by_id(&id).unwrap().unwrap().name.as_deref(), Some("Invoice for May"));
        db.rename_entry(&id, None).unwrap();
        assert_eq!(db.get_entry_by_id(&id).unwrap().unwrap().name, None);
        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn a_delete_can_be_taken_back_whole() {
        let (db, dir) = fresh("undo");
        let picture = dir.join("media").join("p.png");
        fs::write(&picture, b"picture").unwrap();
        for (id, text) in [("a", "one"), ("b", "two"), ("c", "three")] { put(&db, id, "text", text); }
        db.insert_entry(&mut ClipItem { id: "p".into(), content_type: "image".into(), title: "Image".into(), image_path: Some(picture.to_string_lossy().into()), ocr_text: Some("read words".into()), ..Default::default() }).unwrap();
        let col = db.create_collection("Travel".into(), None, None).unwrap();
        for id in ["a", "p"] { db.add_clip_to_collection(id, &col.id).unwrap(); db.toggle_pin(id).unwrap(); }
        db.rename_entry("a", Some("Named")).unwrap();
        aged(&db, "a", 3);
        let before = db.get_all_entries(None, None, false, None).unwrap();
        let mut gone = db.take_entries(&["a".into(), "p".into()]).unwrap();
        assert_eq!(there(&db), ["b", "c"]);
        assert!(!picture.exists(), "set aside, not in the way");
        assert_eq!(db.put_back(&mut gone).unwrap(), 2);
        drop(gone);
        let after = db.get_all_entries(None, None, false, None).unwrap();
        assert_eq!(serde_json::to_string(&before).unwrap(), serde_json::to_string(&after).unwrap(), "everything as it was, in the same order");
        assert_eq!(fs::read(&picture).unwrap(), b"picture");
        let mut homes = db.memberships().unwrap(); homes.sort();
        assert_eq!(homes, [("a".to_owned(), "Travel".to_owned()), ("p".to_owned(), "Travel".to_owned())]);
        // Not taken back, the picture goes for good.
        let gone = db.take_entries(&["p".into()]).unwrap();
        drop(gone);
        assert!(!picture.exists() && fs::read_dir(dir.join("media").join(HELD)).unwrap().next().is_none());
        // Its collection may be gone by then.
        let mut gone = db.take_entries(&["a".into()]).unwrap();
        db.delete_collection(&col.id, false).unwrap();
        assert_eq!(db.put_back(&mut gone).unwrap(), 1);
        assert_eq!(there(&db), ["a", "b", "c"]);
        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn a_secret_past_its_time_does_not_come_back() {
        let (db, dir) = fresh("secret");
        put(&db, "s", "text", "hidden");
        db.conn.lock().unwrap().execute("UPDATE entries SET expires_at = '2020-01-01 00:00:00' WHERE id = 's'", []).unwrap();
        let mut gone = db.take_entries(&["s".into()]).unwrap();
        assert_eq!(db.put_back(&mut gone).unwrap(), 0);
        assert!(there(&db).is_empty());
        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn a_snippet_comes_back_with_its_keyword() {
        let (db, dir) = fresh("snippet");
        db.create_snippet("Sign-off".into(), "/sig".into(), "Best".into(), vec!["mail".into()], None, false).unwrap();
        let old = serde_json::to_string(&db.list_snippets().unwrap()).unwrap();
        let all = db.list_snippets().unwrap();
        let id = all.iter().find(|x| x.name == "Sign-off").unwrap().id.clone();
        let mut gone = db.take_snippet(&id).unwrap();
        assert!(gone.is_snippet() && db.list_snippets().unwrap().len() == all.len() - 1);
        assert_eq!(db.put_back(&mut gone).unwrap(), 1);
        assert_eq!(serde_json::to_string(&db.list_snippets().unwrap()).unwrap(), old);
        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn a_type_can_have_a_time_of_its_own() {
        let (db, dir) = fresh("kinds");
        for (id, kind, days) in [("i5", "image", 5), ("i20", "image", 20), ("istar", "image", 90), ("ilock", "image", 90), ("t20", "text", 20), ("t40", "text", 40), ("l400", "link", 400)] { put(&db, id, kind, id); aged(&db, id, days); }
        db.toggle_pin("istar").unwrap();
        let col = db.create_collection("Private".into(), None, None).unwrap();
        db.add_clip_to_collection("ilock", &col.id).unwrap();
        db.set_collection_pin(&col.id, "1234").unwrap();
        // Images a week, links for ever, the rest thirty days.
        let mut l = Limits::new(30, 0);
        l.kinds = [("image".to_owned(), 7), ("link".to_owned(), 0)].into();
        assert_eq!(db.would_trim(&l).unwrap(), 2, "it says beforehand how many go");
        db.trim_history(&l).unwrap();
        assert_eq!(there(&db), ["i5", "istar", "l400", "t20"]);
        // Locked ones aren't listed, but they are there.
        assert!(db.get_entry_by_id("ilock").unwrap().is_some());
        // Kept for ever, except one type.
        l.days = 0;
        l.kinds = [("text".to_owned(), 7)].into();
        db.trim_history(&l).unwrap();
        assert_eq!(there(&db), ["i5", "istar", "l400"]);
        assert!(db.get_entry_by_id("ilock").unwrap().is_some());
        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn joined_copies_come_apart_again() {
        let (db, dir) = fresh("unjoin");
        let text = |id: &str| db.get_entry_by_id(id).unwrap().unwrap().text_content.unwrap();
        // Copies of several lines, and letters of several bytes.
        let parts = ["é first\nof two lines\n", "\nsecond", "https://example.com/a"];
        put(&db, "a", "text", parts[0]);
        assert_eq!(db.merged_in("a"), None);
        db.append_to_clip("a", parts[1]).unwrap();
        assert_eq!(db.merged_in("a"), Some(2));
        db.append_to_clip("a", parts[2]).unwrap();
        // The same words once more are not another copy.
        db.append_to_clip("a", parts[2]).unwrap();
        assert_eq!(db.merged().unwrap(), [("a".to_owned(), 3)]);
        let col = db.create_collection("Box".into(), None, None).unwrap();
        db.add_clip_to_collection("a", &col.id).unwrap();
        db.toggle_pin("a").unwrap();
        let ids = db.split_merged("a").unwrap();
        assert_eq!(ids.iter().map(|x| text(x)).collect::<Vec<_>>(), parts);
        assert_eq!(ids[0], "a");
        assert_eq!(db.get_overlay_entries(10).unwrap().iter().map(|c| c.id.clone()).collect::<Vec<_>>(), ids.iter().rev().cloned().collect::<Vec<_>>(), "the last copy on top");
        for id in &ids { assert!(db.get_entry_by_id(id).unwrap().unwrap().is_pinned); }
        assert_eq!(db.memberships().unwrap().len(), 3);
        assert_eq!(db.get_entry_by_id(&ids[2]).unwrap().unwrap().content_type, "link");
        assert!(db.merged().unwrap().is_empty() && db.split_merged("a").is_err());
        // Joined with an older clip, which was joined itself.
        put(&db, "b", "text", "one");
        db.append_to_clip("b", "two").unwrap();
        let mut new = ClipItem { id: "c".into(), content_type: "text".into(), ..Default::default() };
        db.merge_into_new("b", &mut new, "three").unwrap();
        assert_eq!((db.merged_in("b"), db.merged_in("c")), (Some(2), Some(3)));
        // Words that were changed by hand are one clip from then on.
        db.update_entry_text("b", "one\ntwo").unwrap();
        assert_eq!(db.merged_in("b"), Some(2));
        db.update_entry_text("b", "one\ntwx").unwrap();
        assert_eq!(db.merged_in("b"), None);
        assert_eq!(db.split_merged("c").unwrap().iter().map(|x| text(x)).collect::<Vec<_>>(), ["one", "two", "three"]);
        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn merging_leaves_an_older_clip_alone() {
        let (db, dir) = fresh("merge");
        put(&db, "old", "text", "first");
        let mut new = ClipItem { id: "new".into(), content_type: "text".into(), text_content: Some("second".into()), ..Default::default() };
        let both = db.merge_into_new("old", &mut new, "second").unwrap();
        assert_eq!((both.id.as_str(), both.text_content.as_deref()), ("new", Some("first\nsecond")));
        assert_eq!(db.get_entry_by_id("old").unwrap().unwrap().text_content.as_deref(), Some("first"));
        let _ = fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod work_tests {
    use super::*;
    fn db(name: &str) -> (DbState, PathBuf) {
        let at = std::env::temp_dir().join(format!("carbon-work-{name}-{}.db", std::process::id()));
        let _ = fs::remove_file(&at);
        (DbState::new(at.clone()).unwrap(), at)
    }
    fn add(db: &DbState, id: &str, secret: bool) { let mut c = crate::paste::build_text_clip_item(&format!("words of {id}")); (c.id, c.is_sensitive) = (id.into(), secret); db.insert_entry(&mut c).unwrap() }
    #[test]
    fn a_session_takes_every_copy_and_keeps_it() {
        let (db, at) = db("session");
        let (a, b) = (db.create_collection("Ideas".into(), None, None).unwrap().id, db.create_collection("Other".into(), None, None).unwrap().id);
        add(&db, "before", false); db.captured("before", None).unwrap();
        db.record_into(Some(&a)).unwrap();
        add(&db, "one", false); db.captured("one", Some("https://x.com/1")).unwrap(); db.captured("one", None).unwrap();
        add(&db, "secret", true); db.captured("secret", None).unwrap();
        db.record_into(Some(&b)).unwrap();
        add(&db, "two", false); db.captured("two", None).unwrap();
        db.record_into(None).unwrap();
        add(&db, "after", false); db.captured("after", None).unwrap();
        let mut m = db.memberships().unwrap(); m.sort();
        assert_eq!(m.len(), 2, "{m:?}");
        assert_eq!((db.get_clip_collection_ids("one").unwrap(), db.get_clip_collection_ids("two").unwrap()), (vec![a.clone()], vec![b]));
        assert_eq!(db.pages().unwrap(), [("one".to_owned(), "https://x.com/1".to_owned())]);
        db.came_from("one", "https://x.com/2", Some("https://x.com/2#:~:text=a")).unwrap();
        assert_eq!((db.pages().unwrap()[0].1.as_str(), db.spot("one").as_deref()), ("https://x.com/2", Some("https://x.com/2#:~:text=a")));
        db.captured("one", Some("https://x.com/3")).unwrap();
        assert_eq!(db.spot("one").as_deref(), Some("https://x.com/3"), "copied elsewhere, the old place is gone");
        assert!(db.list_collections().unwrap().iter().all(|c| c.session && !c.recording));
        // A year later only what no session holds is gone.
        db.conn.lock().unwrap().execute("UPDATE entries SET created_at = '2020-01-01 10:00:00'", []).unwrap();
        db.trim_history(&crate::settings::AppSettings::default().limits()).unwrap();
        let left: Vec<_> = { let mut v: Vec<_> = db.get_all_entries(None, None, false, None).unwrap().into_iter().map(|c| c.id).collect(); v.sort(); v };
        assert_eq!(left, ["one", "two"]);
        drop(db); let _ = fs::remove_file(at);
    }
    #[test]
    fn remembers_where_things_were_pasted() {
        let (db, at) = db("pastes");
        add(&db, "a", false); add(&db, "s", true);
        for n in 0..25 { db.pasted_into("a", if n == 24 { "Slack" } else { "Notes" }).unwrap() }
        db.pasted_into("s", "Notes").unwrap(); db.pasted_into("gone", "Notes").unwrap();
        let p = db.pastes("a").unwrap();
        assert_eq!((p.len(), p[0].0.as_str()), (20, "Slack"));
        assert!(db.pastes("s").unwrap().is_empty() && db.pastes("gone").unwrap().is_empty());
        db.conn.lock().unwrap().execute("DELETE FROM entries", []).unwrap(); db.sweep_pastes().unwrap();
        assert!(db.pastes("a").unwrap().is_empty());
        drop(db); let _ = fs::remove_file(at);
    }
    #[test]
    fn a_reminder_rings_once_and_keeps_its_clip() {
        let (db, _dir) = super::tests::fresh("remind");
        let at = |t: &str| chrono::NaiveDateTime::parse_from_str(t, crate::remind::KEPT).unwrap();
        for id in ["a", "b", "c", "secret"] { let mut c = crate::paste::build_text_clip_item(id); (c.id, c.is_sensitive) = (id.into(), id == "secret"); db.insert_entry(&mut c).unwrap(); }
        assert!(db.set_reminder("a", Some(at("2026-12-26 10:00:00"))).unwrap() && db.set_reminder("b", Some(at("2026-12-25 18:00:00"))).unwrap());
        assert!(!db.set_reminder("secret", Some(at("2026-12-25 18:00:00"))).unwrap(), "a secret is never brought up");
        assert!(!db.set_reminder("nobody", Some(at("2026-12-25 18:00:00"))).unwrap());
        assert_eq!(db.next_reminder(), Some(at("2026-12-25 18:00:00")));
        assert_eq!(db.ring(at("2026-12-25 17:59:59")).unwrap(), vec![]);
        // Off for two days: both at once, and never again.
        assert_eq!(db.ring(at("2026-12-27 08:00:00")).unwrap().iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["b", "a"]);
        assert_eq!((db.ring(at("2026-12-28 08:00:00")).unwrap().len(), db.next_reminder()), (0, None));
        assert!(db.reminders().unwrap().iter().all(|r| r.rang), "they stay marked");
        // Clearing the history leaves them; what has none goes.
        db.clear_unpinned().unwrap();
        let left: Vec<String> = db.get_all_entries(None, None, false, None).unwrap().into_iter().map(|c| c.id).filter(|x| x != "secret").collect();
        assert!(left.len() == 2 && !left.contains(&"c".to_owned()), "{left:?}");
        // Pasting deals with one that is due, and leaves one that is still to come.
        db.pasted_into("a", "notepad.exe").unwrap();
        db.set_reminder("b", Some(at("2026-12-30 10:00:00"))).unwrap();
        db.pasted_into("b", "notepad.exe").unwrap();
        db.settle_reminder("b");
        assert_eq!(db.reminders().unwrap(), vec![crate::remind::Reminder { id: "b".into(), at: at("2026-12-30 10:00:00"), rang: false }]);
        // Deleted and brought back, it still rings.
        let mut gone = db.take_entries(&["b".into()]).unwrap();
        assert!(db.next_reminder().is_none());
        db.put_back(&mut gone).unwrap();
        assert_eq!(db.ring(at("2026-12-30 10:00:00")).unwrap().len(), 1);
    }
    #[test]
    fn a_table_is_kept_with_its_picture() {
        let (db, _dir) = super::tests::fresh("table");
        for id in ["a", "b", "c"] { let mut c = crate::paste::build_text_clip_item(id); c.id = id.into(); db.insert_entry(&mut c).unwrap(); }
        let t = crate::table::Table { cells: vec![vec!["A \"q\"".into(), "".into()], vec!["ü|".into(), "2".into()]] };
        db.set_table("a", Some(&t), false).unwrap();
        db.set_table("b", None, false).unwrap();
        let mut all = db.tables().unwrap();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(all.iter().map(|x| (x.0.as_str(), x.1.as_ref().map(|t| t.cells.clone()))).collect::<Vec<_>>(), [("a", Some(t.cells)), ("b", None)], "one nobody read is in neither");
        // Read by an older Carbon: read again, unless somebody corrected it.
        db.conn.lock().unwrap().execute("UPDATE entries SET table_json = '{\"cells\":[[\"a\"]]}' WHERE id = 'a'", []).unwrap();
        db.conn.lock().unwrap().execute("UPDATE entries SET table_json = '' WHERE id = 'b'", []).unwrap();
        db.conn.lock().unwrap().execute("UPDATE entries SET table_json = '{\"cells\":[[\"c\"]],\"by\":1,\"own\":true}' WHERE id = 'c'", []).unwrap();
        assert_eq!(db.tables().unwrap().iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["c"]);
    }
}
