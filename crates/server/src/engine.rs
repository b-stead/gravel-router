//! Routing state derived from `profiles/`: legal verdicts and one cost table per profile.
//! Rebuilt and swapped atomically whenever a file in that directory changes.

use graph::Graph;
use routing::{CostTable, Legal, LegalRules, Profile};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
    time::{Duration, Instant, SystemTime},
};

pub struct Engine {
    pub rules: LegalRules,
    pub legal: Legal,
    pub tables: BTreeMap<String, Arc<CostTable>>,
}

impl Engine {
    pub fn build(graph: &Graph, dir: &Path) -> anyhow::Result<Self> {
        let rules = LegalRules::load(&dir.join("legal.toml"))?;
        let legal = Legal::build(graph, &rules);
        let mut tables = BTreeMap::new();
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "toml") && p.file_stem().is_some_and(|s| s != "legal"))
            .collect();
        files.sort();
        for f in files {
            let profile = Profile::load(&f)?;
            tables.insert(profile.id.clone(), Arc::new(CostTable::build(graph, &legal, profile)));
        }
        anyhow::ensure!(!tables.is_empty(), "no routing profiles in {}", dir.display());
        Ok(Self { rules, legal, tables })
    }
}

type Fingerprint = Vec<(PathBuf, Option<SystemTime>, u64)>;

fn fingerprint(dir: &Path) -> Fingerprint {
    let mut v: Fingerprint = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "toml"))
        .map(|e| {
            let md = e.metadata().ok();
            (
                e.path(),
                md.as_ref().and_then(|m| m.modified().ok()),
                md.map_or(0, |m| m.len()),
            )
        })
        .collect();
    v.sort();
    v
}

/// Shared, swappable engine plus the outcome of the last reload (shown by `/api/health`).
pub struct Live {
    pub engine: RwLock<Arc<Engine>>,
    pub reload_error: RwLock<Option<String>>,
    /// Bumped on every successful reload so the frontend knows to re-route.
    pub generation: std::sync::atomic::AtomicU64,
}

impl Live {
    pub fn current(&self) -> Arc<Engine> {
        self.engine.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Poll the profiles directory and rebuild on change. A file that fails to parse leaves the
/// previous engine in place and records the error.
pub fn watch(live: Arc<Live>, graph: Arc<Graph>, dir: PathBuf) {
    tokio::spawn(async move {
        let mut seen = fingerprint(&dir);
        loop {
            tokio::time::sleep(Duration::from_millis(1000)).await;
            let now = fingerprint(&dir);
            if now == seen {
                continue;
            }
            // editors write in several steps: wait for the directory to settle
            tokio::time::sleep(Duration::from_millis(300)).await;
            seen = fingerprint(&dir);
            let (g, d) = (graph.clone(), dir.clone());
            let started = Instant::now();
            match tokio::task::spawn_blocking(move || Engine::build(&g, &d)).await {
                Ok(Ok(engine)) => {
                    let ids: Vec<_> = engine.tables.keys().cloned().collect();
                    *live.engine.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(engine);
                    *live.reload_error.write().unwrap_or_else(|e| e.into_inner()) = None;
                    live.generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    tracing::info!(
                        "profiles reloaded in {:.2}s: {}",
                        started.elapsed().as_secs_f64(),
                        ids.join(", ")
                    );
                }
                Ok(Err(e)) => {
                    tracing::warn!("profile reload failed, keeping the previous profiles: {e}");
                    *live.reload_error.write().unwrap_or_else(|e| e.into_inner()) = Some(e.to_string());
                }
                Err(e) => tracing::error!("profile reload task failed: {e}"),
            }
        }
    });
}
