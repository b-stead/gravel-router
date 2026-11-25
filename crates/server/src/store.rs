//! Saved routes in `data/routes.sqlite`.

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::Path,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

pub struct Store {
    db: Mutex<Connection>,
}

/// Body of `POST /api/routes`; every field is optional on `PUT`.
#[derive(Deserialize, Default)]
pub struct RouteInput {
    pub name: Option<String>,
    pub profile: Option<String>,
    /// `[[lon, lat], …]`
    pub waypoints: Option<Value>,
    /// GeoJSON geometry (LineString with elevation)
    pub geometry: Option<Value>,
    /// The route's properties as returned by `/api/route`
    pub stats: Option<Value>,
}

#[derive(Serialize)]
pub struct RouteSummary {
    pub id: i64,
    pub name: String,
    pub profile: String,
    pub distance_m: f64,
    pub ascent_m: f64,
    pub created: i64,
    pub updated: i64,
}

#[derive(Serialize)]
pub struct SavedRoute {
    #[serde(flatten)]
    pub summary: RouteSummary,
    pub waypoints: Value,
    pub geometry: Value,
    pub stats: Value,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn stat(stats: &Value, key: &str) -> f64 {
    stats.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS routes (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 name TEXT NOT NULL,
                 profile TEXT NOT NULL,
                 waypoints TEXT NOT NULL,
                 geometry TEXT NOT NULL,
                 stats TEXT NOT NULL,
                 distance_m REAL NOT NULL,
                 ascent_m REAL NOT NULL,
                 created INTEGER NOT NULL,
                 updated INTEGER NOT NULL
             );",
        )?;
        Ok(Self { db: Mutex::new(db) })
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn list(&self) -> rusqlite::Result<Vec<RouteSummary>> {
        let db = self.db();
        let mut q = db.prepare(
            "SELECT id, name, profile, distance_m, ascent_m, created, updated FROM routes ORDER BY updated DESC, id DESC",
        )?;
        let rows = q.query_map([], |r| {
            Ok(RouteSummary {
                id: r.get(0)?,
                name: r.get(1)?,
                profile: r.get(2)?,
                distance_m: r.get(3)?,
                ascent_m: r.get(4)?,
                created: r.get(5)?,
                updated: r.get(6)?,
            })
        })?;
        rows.collect()
    }

    pub fn get(&self, id: i64) -> rusqlite::Result<Option<SavedRoute>> {
        let json = |s: String| serde_json::from_str(&s).unwrap_or(Value::Null);
        self.db()
            .query_row(
                "SELECT id, name, profile, distance_m, ascent_m, created, updated, waypoints, geometry, stats
                 FROM routes WHERE id = ?1",
                [id],
                |r| {
                    Ok(SavedRoute {
                        summary: RouteSummary {
                            id: r.get(0)?,
                            name: r.get(1)?,
                            profile: r.get(2)?,
                            distance_m: r.get(3)?,
                            ascent_m: r.get(4)?,
                            created: r.get(5)?,
                            updated: r.get(6)?,
                        },
                        waypoints: json(r.get(7)?),
                        geometry: json(r.get(8)?),
                        stats: json(r.get(9)?),
                    })
                },
            )
            .optional()
    }

    pub fn create(&self, input: RouteInput) -> rusqlite::Result<i64> {
        let stats = input.stats.unwrap_or_else(|| Value::Object(Default::default()));
        let t = now();
        let db = self.db();
        db.execute(
            "INSERT INTO routes (name, profile, waypoints, geometry, stats, distance_m, ascent_m, created, updated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            (
                input
                    .name
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| "Untitled route".into()),
                input.profile.unwrap_or_else(|| "gravel".into()),
                input.waypoints.unwrap_or(Value::Array(vec![])).to_string(),
                input.geometry.unwrap_or(Value::Null).to_string(),
                stats.to_string(),
                stat(&stats, "distance_m"),
                stat(&stats, "ascent_m"),
                t,
            ),
        )?;
        Ok(db.last_insert_rowid())
    }

    /// Update the fields present in `input`; returns false if there is no such route.
    pub fn update(&self, id: i64, input: RouteInput) -> rusqlite::Result<bool> {
        let mut db = self.db();
        let tx = db.transaction()?;
        if tx
            .query_row("SELECT 1 FROM routes WHERE id = ?1", [id], |_| Ok(()))
            .optional()?
            .is_none()
        {
            return Ok(false);
        }
        if let Some(name) = input.name.filter(|n| !n.trim().is_empty()) {
            tx.execute("UPDATE routes SET name = ?2 WHERE id = ?1", (id, name))?;
        }
        if let Some(profile) = input.profile {
            tx.execute("UPDATE routes SET profile = ?2 WHERE id = ?1", (id, profile))?;
        }
        if let Some(w) = input.waypoints {
            tx.execute("UPDATE routes SET waypoints = ?2 WHERE id = ?1", (id, w.to_string()))?;
        }
        if let Some(g) = input.geometry {
            tx.execute("UPDATE routes SET geometry = ?2 WHERE id = ?1", (id, g.to_string()))?;
        }
        if let Some(s) = input.stats {
            tx.execute(
                "UPDATE routes SET stats = ?2, distance_m = ?3, ascent_m = ?4 WHERE id = ?1",
                (id, s.to_string(), stat(&s, "distance_m"), stat(&s, "ascent_m")),
            )?;
        }
        tx.execute("UPDATE routes SET updated = ?2 WHERE id = ?1", (id, now()))?;
        tx.commit()?;
        Ok(true)
    }

    pub fn delete(&self, id: i64) -> rusqlite::Result<bool> {
        Ok(self.db().execute("DELETE FROM routes WHERE id = ?1", [id])? > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn crud_survives_reopening() {
        let dir = std::env::temp_dir().join(format!("store-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("routes.sqlite");
        let id = {
            let s = Store::open(&path).unwrap();
            s.create(RouteInput {
                name: Some("Surrey loop".into()),
                profile: Some("gravel".into()),
                waypoints: Some(json!([[-0.33, 51.44], [-0.37, 51.17]])),
                geometry: Some(
                    json!({"type": "LineString", "coordinates": [[-0.33, 51.44, 9.5], [-0.37, 51.17, 290.0]]}),
                ),
                stats: Some(json!({"distance_m": 61200.0, "ascent_m": 812.0})),
            })
            .unwrap()
        };
        // a new connection (i.e. after a server restart) still sees it
        let s = Store::open(&path).unwrap();
        let list = s.list().unwrap();
        assert_eq!(
            (list.len(), list[0].id, list[0].distance_m, list[0].ascent_m),
            (1, id, 61200.0, 812.0)
        );
        let got = s.get(id).unwrap().unwrap();
        assert_eq!(got.summary.name, "Surrey loop");
        assert_eq!(got.geometry["coordinates"][1][2], 290.0);

        assert!(s
            .update(
                id,
                RouteInput {
                    name: Some("Renamed".into()),
                    ..Default::default()
                }
            )
            .unwrap());
        let got = s.get(id).unwrap().unwrap();
        assert_eq!(got.summary.name, "Renamed");
        assert_eq!(got.waypoints[0][0], -0.33, "rename leaves the rest untouched");
        assert!(!s.update(id + 1, RouteInput::default()).unwrap());

        assert!(s.delete(id).unwrap());
        assert!(!s.delete(id).unwrap());
        assert!(s.get(id).unwrap().is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
