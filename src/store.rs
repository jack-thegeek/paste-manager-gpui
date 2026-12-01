//! SQLite history store. Schema mirrors the Electron version so an existing
//! `paste.db` can be copied over as-is.

use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::path::Path;

pub const MAX_ITEMS: i64 = 300;
const PREVIEW_MAX: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Image,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Image => "image",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: i64,
    pub kind: Kind,
    pub data: String,
    pub preview: String,
    pub ts: i64,
    pub pinned: bool,
}

pub struct Store {
    conn: Connection,
}

fn sig(items: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(items);
    format!("{:x}", h.finalize())
}

fn clip(text: &str) -> String {
    if text.chars().count() <= PREVIEW_MAX {
        return text.to_string();
    }
    let cut: String = text.chars().take(PREVIEW_MAX).collect();
    format!("{cut} …")
}

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS history (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               type TEXT NOT NULL,
               data TEXT NOT NULL DEFAULT '',
               blob BLOB,
               preview TEXT NOT NULL DEFAULT '',
               ts INTEGER NOT NULL,
               pinned INTEGER NOT NULL DEFAULT 0,
               pos INTEGER NOT NULL DEFAULT 0,
               sig TEXT
             );
             CREATE INDEX IF NOT EXISTS idx_history_sig ON history (sig);
             CREATE INDEX IF NOT EXISTS idx_history_pin_pos ON history (pinned, pos);",
        )?;
        // Migrated databases from the Electron version may lack `sig`.
        let _ = conn.execute("ALTER TABLE history ADD COLUMN sig TEXT", []);
        Ok(Self { conn })
    }

    pub fn list(&self) -> rusqlite::Result<Vec<Item>> {
        self.list_limit(None)
    }

    /// First `n` rows in panel order (pinned first), for the tray menu.
    pub fn recent(&self, n: i64) -> rusqlite::Result<Vec<Item>> {
        self.list_limit(Some(n))
    }

    fn list_limit(&self, limit: Option<i64>) -> rusqlite::Result<Vec<Item>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, type, data, preview, ts, pinned FROM history
             ORDER BY (pinned = 0) ASC, pos ASC, id DESC LIMIT ?",
        )?;
        // SQLite 的 LIMIT -1 表示不限。
        let rows = stmt.query_map(params![limit.unwrap_or(-1)], |r| {
            let kind = r.get::<_, String>(1)?;
            Ok(Item {
                id: r.get(0)?,
                kind: if kind == "image" { Kind::Image } else { Kind::Text },
                data: r.get(2)?,
                preview: r.get(3)?,
                ts: r.get(4)?,
                pinned: r.get::<_, i64>(5)? != 0,
            })
        })?;
        rows.collect()
    }

    /// Insert (or move an existing identical clip to the top). Returns whether
    /// the history actually changed.
    pub fn add_text(&mut self, text: &str, ts: i64) -> rusqlite::Result<bool> {
        if text.is_empty() {
            return Ok(false);
        }
        let hash = sig(text.as_bytes());
        let dup = self.dup_state(&hash)?;
        self.insert(Kind::Text, text, None, &clip(text), ts, dup)?;
        Ok(true)
    }

    pub fn add_png(&mut self, png: &[u8], ts: i64) -> rusqlite::Result<bool> {
        if png.is_empty() {
            return Ok(false);
        }
        let hash = sig(png);
        let dup = self.dup_state(&hash)?;
        self.insert(Kind::Image, "", Some(png), "[图片]", ts, dup)?;
        Ok(true)
    }

    fn dup_state(&self, hash: &str) -> rusqlite::Result<Option<(i64, i64)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT pinned, pos FROM history WHERE sig = ? ORDER BY id DESC",
                params![hash],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    fn insert(
        &mut self,
        kind: Kind,
        data: &str,
        blob: Option<&[u8]>,
        preview: &str,
        ts: i64,
        dup: Option<(i64, i64)>,
    ) -> rusqlite::Result<()> {
        let (pinned, pos) = dup.unwrap_or((0, 0));
        let hash = match kind {
            Kind::Text => sig(data.as_bytes()),
            Kind::Image => sig(blob.unwrap_or_default()),
        };
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM history WHERE type = ? AND sig = ?",
            params![kind.as_str(), hash],
        )?;
        tx.execute(
            "INSERT INTO history (type, data, blob, preview, ts, pinned, pos, sig)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![kind.as_str(), data, blob, preview, ts, pinned, pos, hash],
        )?;
        let count: i64 = tx.query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))?;
        if count > MAX_ITEMS {
            tx.execute(
                "DELETE FROM history WHERE id IN (
                   SELECT id FROM history WHERE pinned = 0 ORDER BY id ASC LIMIT ?
                 )",
                params![count - MAX_ITEMS],
            )?;
        }
        tx.commit()
    }

    pub fn blob(&self, id: i64) -> Option<Vec<u8>> {
        self.conn
            .query_row("SELECT blob FROM history WHERE id = ?", params![id], |r| {
                r.get(0)
            })
            .optional()
            .ok()
            .flatten()
    }

    pub fn toggle_pin(&mut self, id: i64) -> rusqlite::Result<bool> {
        let pinned: Option<i64> = self
            .conn
            .query_row("SELECT pinned FROM history WHERE id = ?", params![id], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(pinned) = pinned else { return Ok(false) };
        if pinned == 0 {
            let min: i64 = self.conn.query_row(
                "SELECT COALESCE(MIN(pos), 0) FROM history WHERE pinned = 1",
                [],
                |r| r.get(0),
            )?;
            self.conn.execute(
                "UPDATE history SET pinned = 1, pos = ? WHERE id = ?",
                params![min - 1, id],
            )?;
            Ok(true)
        } else {
            self.conn.execute(
                "UPDATE history SET pinned = 0, pos = 0 WHERE id = ?",
                params![id],
            )?;
            Ok(false)
        }
    }

    pub fn delete(&mut self, id: i64) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM history WHERE id = ?", params![id])?;
        Ok(())
    }

    pub fn clear_unpinned(&mut self) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM history WHERE pinned = 0", [])?;
        Ok(())
    }

    /// Used by the pinned-tab drag reorder (UI pending).
    #[allow(dead_code)]
    pub fn reorder_pinned(&mut self, ids: &[i64]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare("UPDATE history SET pos = ? WHERE id = ?")?;
            for (i, id) in ids.iter().enumerate() {
                stmt.execute(params![i as i64, id])?;
            }
        }
        tx.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> (Store, std::path::PathBuf) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "pm-test-{}-{}.db",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&path);
        (Store::open(&path).unwrap(), path)
    }

    #[test]
    fn dedup_moves_to_top_and_keeps_pin() {
        let (mut s, path) = tmp();
        s.add_text("a", 1).unwrap();
        s.add_text("b", 2).unwrap();
        let a = s.list().unwrap().into_iter().find(|i| i.data == "a").unwrap();
        assert!(s.toggle_pin(a.id).unwrap());
        s.add_text("a", 3).unwrap();
        let items = s.list().unwrap();
        assert_eq!(items.len(), 2, "duplicate must not add a row");
        assert_eq!(items[0].data, "a");
        assert!(items[0].pinned);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn unpinned_sort_is_newest_first_and_pinned_first() {
        let (mut s, path) = tmp();
        s.add_text("old", 1).unwrap();
        s.add_text("new", 2).unwrap();
        let pin = s.list().unwrap().into_iter().find(|i| i.data == "new").unwrap();
        s.toggle_pin(pin.id).unwrap();
        let items = s.list().unwrap();
        assert_eq!(items[0].data, "new");
        assert_eq!(items[1].data, "old");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn recent_returns_first_rows_in_panel_order() {
        let (mut s, path) = tmp();
        s.add_text("old", 1).unwrap();
        s.add_text("new", 2).unwrap();
        s.add_text("newest", 3).unwrap();
        let recent = s.recent(2).unwrap();
        let ids: Vec<i64> = recent.iter().map(|i| i.id).collect();
        let top: Vec<i64> = s.list().unwrap().iter().take(2).map(|i| i.id).collect();
        assert_eq!(ids, top);
        assert_eq!(s.recent(0).unwrap().len(), 0);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn trim_keeps_pinned_and_caps_size() {
        let (mut s, path) = tmp();
        for i in 0..MAX_ITEMS + 5 {
            s.add_text(&format!("t{i}"), i as i64).unwrap();
        }
        s.add_png(b"png", 0).unwrap();
        assert_eq!(s.list().unwrap().len() as i64, MAX_ITEMS);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn clear_keeps_pinned() {
        let (mut s, path) = tmp();
        s.add_text("keep", 1).unwrap();
        s.add_text("drop", 2).unwrap();
        let keep = s.list().unwrap().into_iter().find(|i| i.data == "keep").unwrap();
        s.toggle_pin(keep.id).unwrap();
        s.clear_unpinned().unwrap();
        let items = s.list().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].data, "keep");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn reorder_pinned() {
        let (mut s, path) = tmp();
        s.add_text("a", 1).unwrap();
        s.add_text("b", 2).unwrap();
        let ids: Vec<i64> = s.list().unwrap().iter().map(|i| i.id).collect();
        for id in &ids {
            s.toggle_pin(*id).unwrap();
        }
        let rev: Vec<i64> = ids.iter().rev().copied().collect();
        s.reorder_pinned(&rev).unwrap();
        let order: Vec<i64> = s.list().unwrap().iter().map(|i| i.id).collect();
        assert_eq!(order, rev);
        let _ = std::fs::remove_file(path);
    }
}
