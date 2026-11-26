//! Local image history in SQLite (data/history.db). WAL + FULL sync to survive unsafe removal.

use crate::paths::now_ms;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;

pub struct Store {
    conn: Mutex<Connection>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImageRecord {
    pub id: String,
    /// File name in data/images.
    pub file: String,
    /// The instruction (edit) or description (create).
    pub prompt: String,
    pub negative: Option<String>,
    pub model_id: Option<String>,
    /// Generation settings. For edits also `mode` ("edit" | "retouch"), `source` (file name in
    /// data/uploads), `masked` and `strength`.
    pub params: serde_json::Value,
    pub created_at: i64,
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

impl Store {
    pub fn open(path: &Path) -> anyhow::Result<Store> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=FULL;
             CREATE TABLE IF NOT EXISTS images(
               id TEXT PRIMARY KEY, file TEXT NOT NULL, prompt TEXT NOT NULL, negative TEXT,
               model_id TEXT, params TEXT NOT NULL, created_at INTEGER NOT NULL);",
        )?;
        Ok(Store { conn: Mutex::new(conn) })
    }

    fn c(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Fold the WAL back into the main file (call on idle/exit) so the drive can be removed safely.
    pub fn checkpoint(&self) {
        let _ = self.c().execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }

    pub fn add_image(&self, file: &str, prompt: &str, negative: Option<&str>, model_id: &str, params_json: &serde_json::Value) -> anyhow::Result<ImageRecord> {
        let rec = ImageRecord {
            id: new_id(),
            file: file.to_string(),
            prompt: prompt.to_string(),
            negative: negative.filter(|n| !n.is_empty()).map(str::to_string),
            model_id: Some(model_id.to_string()),
            params: params_json.clone(),
            created_at: now_ms(),
        };
        self.c().execute(
            "INSERT INTO images(id,file,prompt,negative,model_id,params,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![rec.id, rec.file, rec.prompt, rec.negative, rec.model_id, rec.params.to_string(), rec.created_at],
        )?;
        Ok(rec)
    }

    pub fn list_images(&self) -> anyhow::Result<Vec<ImageRecord>> {
        let c = self.c();
        let mut st = c.prepare("SELECT id,file,prompt,negative,model_id,params,created_at FROM images ORDER BY created_at DESC")?;
        let rows = st.query_map([], |r| {
            let p: String = r.get(5)?;
            Ok(ImageRecord {
                id: r.get(0)?,
                file: r.get(1)?,
                prompt: r.get(2)?,
                negative: r.get(3)?,
                model_id: r.get(4)?,
                params: serde_json::from_str(&p).unwrap_or(serde_json::Value::Null),
                created_at: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Deletes the record. Returns its output file and, when no other record still uses it, its source
    /// upload, so the caller can delete those files.
    pub fn delete_image(&self, id: &str) -> anyhow::Result<(Option<String>, Option<String>)> {
        let c = self.c();
        let row: Option<(String, String)> =
            c.query_row("SELECT file, params FROM images WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        c.execute("DELETE FROM images WHERE id=?1", [id])?;
        let Some((file, params)) = row else { return Ok((None, None)) };
        let source = serde_json::from_str::<serde_json::Value>(&params)
            .ok()
            .and_then(|p| p.get("source").and_then(|s| s.as_str()).map(str::to_string));
        let source = match source {
            Some(s) => {
                let still_used: i64 = c.query_row(
                    "SELECT COUNT(*) FROM images WHERE json_extract(params,'$.source')=?1",
                    [&s],
                    |r| r.get(0),
                )?;
                (still_used == 0).then_some(s)
            }
            None => None,
        };
        Ok((Some(file), source))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_upload_deleted_only_with_last_user() {
        let dir = std::env::temp_dir().join(format!("retouch-store-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = Store::open(&dir.join("h.db")).unwrap();
        let p = serde_json::json!({ "mode": "edit", "source": "in.png" });
        let a = s.add_image("a.png", "x", None, "m", &p).unwrap();
        let b = s.add_image("b.png", "y", None, "m", &p).unwrap();
        assert_eq!(s.delete_image(&a.id).unwrap(), (Some("a.png".into()), None));
        assert_eq!(s.delete_image(&b.id).unwrap(), (Some("b.png".into()), Some("in.png".into())));
        assert_eq!(s.delete_image("missing").unwrap(), (None, None));
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }
}
