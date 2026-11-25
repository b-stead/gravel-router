//! Read-only MBTiles access with a small pool of SQLite connections.

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    },
};

const POOL: usize = 8;

pub struct Mbtiles {
    pool: Vec<Mutex<Connection>>,
    next: AtomicUsize,
    pub metadata: HashMap<String, String>,
}

impl Mbtiles {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let open = || {
            Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
        };
        let first = open()?;
        let metadata = first
            .prepare("SELECT name, value FROM metadata")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut pool = vec![Mutex::new(first)];
        for _ in 1..POOL {
            pool.push(Mutex::new(open()?));
        }
        Ok(Self {
            pool,
            next: AtomicUsize::new(0),
            metadata,
        })
    }

    /// Tile bytes for an XYZ address (MBTiles stores rows TMS-flipped). Blocking.
    pub fn tile(&self, z: u8, x: u32, y: u32) -> rusqlite::Result<Option<Vec<u8>>> {
        if z > 30 || x >= (1u32 << z) || y >= (1u32 << z) {
            return Ok(None);
        }
        let row = (1u32 << z) - 1 - y;
        let con = self.pool[self.next.fetch_add(1, Ordering::Relaxed) % POOL]
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut stmt = con.prepare_cached(
            "SELECT tile_data FROM tiles WHERE zoom_level=?1 AND tile_column=?2 AND tile_row=?3",
        )?;
        let data = stmt.query_row((z, x, row), |r| r.get(0)).optional()?;
        Ok(data)
    }
}
