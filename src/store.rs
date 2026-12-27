use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};

use crate::model::{ContentKind, Entry, Settings, thumbnail_name};

pub struct Store {
    conn: Connection,
    pub images_dir: PathBuf,
}

impl Store {
    pub fn open(data_dir: &Path) -> Result<Store, rusqlite::Error> {
        std::fs::create_dir_all(data_dir).ok();
        let images_dir = data_dir.join("images");
        std::fs::create_dir_all(&images_dir).ok();
        let conn = Connection::open(data_dir.join("nonsclip.db"))?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            CREATE TABLE IF NOT EXISTS entries (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                kind TEXT NOT NULL,
                content TEXT NOT NULL,
                hash INTEGER NOT NULL,
                preview TEXT NOT NULL DEFAULT '',
                source_app TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL,
                last_used_at INTEGER NOT NULL DEFAULT 0,
                sort_at INTEGER NOT NULL,
                is_pinned INTEGER NOT NULL DEFAULT 0,
                pinned_order INTEGER NOT NULL DEFAULT 0,
                note TEXT NOT NULL DEFAULT '',
                use_count INTEGER NOT NULL DEFAULT 0,
                tags TEXT NOT NULL DEFAULT '[]',
                size_bytes INTEGER NOT NULL DEFAULT 0,
                width INTEGER NOT NULL DEFAULT 0,
                height INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_entries_hash ON entries(hash);
            CREATE INDEX IF NOT EXISTS idx_entries_sort ON entries(is_pinned DESC, sort_at DESC);
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS tag_colors (
                name TEXT PRIMARY KEY,
                palette INTEGER NOT NULL DEFAULT 0
            );
            ",
        )?;
        Ok(Store { conn, images_dir })
    }

    pub fn load_settings(&self) -> Settings {
        let mut settings = Settings::default();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT value FROM settings WHERE key = 'settings'")
            && let Ok(text) = stmt.query_row([], |row| row.get::<_, String>(0))
            && let Ok(loaded) = serde_json::from_str::<Settings>(&text)
        {
            settings = loaded;
        }
        settings
    }

    pub fn save_settings(&self, settings: &Settings) {
        if let Ok(json) = serde_json::to_string(settings) {
            let _ = self.conn.execute(
                "INSERT INTO settings(key, value) VALUES('settings', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [json],
            );
        }
    }

    pub fn list_entries(&self) -> Vec<Entry> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT id, kind, content, hash, preview, source_app, created_at, last_used_at,
                    sort_at, is_pinned, pinned_order, note, use_count, tags, size_bytes, width, height
             FROM entries
             ORDER BY is_pinned DESC, (CASE WHEN is_pinned = 1 THEN pinned_order ELSE 0 END) DESC, sort_at DESC",
        ) else {
            return Vec::new();
        };
        let rows = stmt.query_map([], |row| {
            let kind: String = row.get(1)?;
            let tags: String = row.get(13)?;
            Ok(Entry {
                id: row.get(0)?,
                kind: ContentKind::parse(&kind),
                content: row.get(2)?,
                hash: row.get(3)?,
                preview: row.get(4)?,
                source_app: row.get(5)?,
                created_at: row.get(6)?,
                last_used_at: row.get(7)?,
                sort_at: row.get(8)?,
                is_pinned: row.get::<_, i64>(9)? != 0,
                pinned_order: row.get(10)?,
                note: row.get(11)?,
                use_count: row.get(12)?,
                tags: serde_json::from_str(&tags).unwrap_or_default(),
                size_bytes: row.get(14)?,
                width: row.get::<_, i64>(15)? as u32,
                height: row.get::<_, i64>(16)? as u32,
            })
        });
        match rows {
            Ok(rows) => rows.filter_map(Result::ok).collect(),
            Err(_) => Vec::new(),
        }
    }

    pub fn find_by_hash(&self, hash: i64) -> Option<i64> {
        self.conn
            .query_row(
                "SELECT id FROM entries WHERE hash = ?1 ORDER BY sort_at DESC LIMIT 1",
                [hash],
                |row| row.get(0),
            )
            .ok()
    }

    pub fn insert_entry(&self, entry: &Entry) -> Option<i64> {
        let tags = serde_json::to_string(&entry.tags).unwrap_or_else(|_| "[]".into());
        self.conn
            .execute(
                "INSERT INTO entries(kind, content, hash, preview, source_app, created_at, last_used_at,
                                    sort_at, is_pinned, pinned_order, note, use_count, tags, size_bytes, width, height)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                params![
                    entry.kind.as_str(),
                    entry.content,
                    entry.hash,
                    entry.preview,
                    entry.source_app,
                    entry.created_at,
                    entry.last_used_at,
                    entry.sort_at,
                    i64::from(entry.is_pinned),
                    entry.pinned_order,
                    entry.note,
                    entry.use_count,
                    tags,
                    entry.size_bytes,
                    entry.width,
                    entry.height,
                ],
            )
            .ok()?;
        Some(self.conn.last_insert_rowid())
    }

    pub fn touch(&self, id: i64, sort_at: i64) {
        let _ = self.conn.execute(
            "UPDATE entries SET sort_at = ?2 WHERE id = ?1",
            params![id, sort_at],
        );
    }

    pub fn mark_used(&self, id: i64, now: i64, move_to_top: bool) {
        if move_to_top {
            let _ = self.conn.execute(
                "UPDATE entries SET last_used_at = ?2, use_count = use_count + 1, sort_at = ?2 WHERE id = ?1",
                params![id, now],
            );
        } else {
            let _ = self.conn.execute(
                "UPDATE entries SET last_used_at = ?2, use_count = use_count + 1 WHERE id = ?1",
                params![id, now],
            );
        }
    }

    pub fn set_pinned(&self, id: i64, pinned: bool, pinned_order: i64) {
        let _ = self.conn.execute(
            "UPDATE entries SET is_pinned = ?2, pinned_order = ?3 WHERE id = ?1",
            params![id, i64::from(pinned), pinned_order],
        );
    }

    pub fn set_kind(&self, id: i64, kind: ContentKind) {
        let _ = self.conn.execute(
            "UPDATE entries SET kind = ?2 WHERE id = ?1",
            params![id, kind.as_str()],
        );
    }

    pub fn set_note(&self, id: i64, note: &str) {
        let _ = self
            .conn
            .execute("UPDATE entries SET note = ?2 WHERE id = ?1", params![id, note]);
    }

    pub fn set_tags(&self, id: i64, tags: &[String]) {
        let json = serde_json::to_string(tags).unwrap_or_else(|_| "[]".into());
        let _ = self
            .conn
            .execute("UPDATE entries SET tags = ?2 WHERE id = ?1", params![id, json]);
    }

    pub fn delete_entry(&self, id: i64) {
        let _ = self
            .conn
            .execute("DELETE FROM entries WHERE id = ?1", [id]);
    }

    /// 清理超过上限的最旧非固定记录，返回需要删除的图片/视频缩略图文件名。
    pub fn trim(&self, max_entries: usize) -> Vec<String> {
        let mut removed = Vec::new();
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT id, kind, content, hash FROM entries
             WHERE is_pinned = 0
             ORDER BY sort_at DESC
             LIMIT -1 OFFSET ?1",
        ) else {
            return removed;
        };
        let rows: Vec<(i64, String, String, i64)> = stmt
            .query_map([max_entries as i64], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default();
        for (id, kind, content, hash) in rows {
            let _ = self
                .conn
                .execute("DELETE FROM entries WHERE id = ?1", [id]);
            if kind == "image" {
                removed.push(content);
            } else if kind == "video" {
                removed.push(thumbnail_name(hash));
            }
        }
        removed
    }

    pub fn tag_palette(&self) -> std::collections::HashMap<String, i64> {
        let mut map = std::collections::HashMap::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT name, palette FROM tag_colors")
            && let Ok(rows) = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))
        {
            for row in rows.flatten() {
                map.insert(row.0, row.1);
            }
        }
        map
    }

    pub fn set_tag_palette(&self, name: &str, palette: i64) {
        let _ = self.conn.execute(
            "INSERT INTO tag_colors(name, palette) VALUES(?1, ?2)
             ON CONFLICT(name) DO UPDATE SET palette = excluded.palette",
            params![name, palette],
        );
    }
}
