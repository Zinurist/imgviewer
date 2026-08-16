//! Folder scan and JPG/ARW pairing (R1).

use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Rendition {
    Jpg,
    Arw,
}

impl Rendition {
    pub fn other(self) -> Self {
        match self {
            Rendition::Jpg => Rendition::Arw,
            Rendition::Arw => Rendition::Jpg,
        }
    }
}

/// Monotonic across the whole process, never reset by a rescan. Opening a second
/// folder must not reuse ids: decodes from the previous folder are still in flight,
/// and a reused id would file the old folder's pixels under a new entry.
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

/// One navigable unit: a basename, with whichever of its two files exist.
/// `id` is stable across deletions so cache keys never dangle (R2).
#[derive(Clone)]
pub struct Entry {
    pub id: u64,
    pub stem: String,
    pub jpg: Option<PathBuf>,
    pub arw: Option<PathBuf>,
}

impl Entry {
    pub fn has(&self, r: Rendition) -> bool {
        self.path(r).is_some()
    }

    pub fn path(&self, r: Rendition) -> Option<&Path> {
        match r {
            Rendition::Jpg => self.jpg.as_deref(),
            Rendition::Arw => self.arw.as_deref(),
        }
    }

    /// Every file belonging to this entry — what R2 trashes as a unit.
    pub fn all_paths(&self) -> Vec<PathBuf> {
        self.jpg.iter().chain(self.arw.iter()).cloned().collect()
    }
}

/// Case-insensitive extension match, grouped by case-insensitive stem.
pub fn scan(dir: &Path) -> Result<Vec<Entry>> {
    let mut groups: BTreeMap<String, (String, Option<PathBuf>, Option<PathBuf>)> = BTreeMap::new();

    for de in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = de?.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let rend = match ext.to_ascii_uppercase().as_str() {
            "JPG" | "JPEG" => Rendition::Jpg,
            "ARW" => Rendition::Arw,
            _ => continue,
        };
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };

        let slot = groups
            .entry(stem.to_ascii_uppercase())
            .or_insert_with(|| (stem.to_string(), None, None));
        match rend {
            Rendition::Jpg => slot.1 = Some(path),
            Rendition::Arw => slot.2 = Some(path),
        }
    }

    Ok(groups
        .into_values()
        .map(|(stem, jpg, arw)| Entry {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            stem,
            jpg,
            arw,
        })
        .collect())
}
