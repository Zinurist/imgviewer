//! Memory-budgeted texture cache.
//!
//! The whole policy, per the design: one configurable byte budget, filled with as
//! many full-resolution frames as fit, LRU-evicted. The sliding window is not
//! configured anywhere — it falls out of the arithmetic.

use crate::decode::Key;
use crate::index::Rendition;
use std::collections::HashMap;

pub struct Tex {
    pub bind: wgpu::BindGroup,
    pub w: u32,
    pub h: u32,
    pub bytes: usize,
}

pub struct Cache {
    map: HashMap<Key, Tex>,
    /// Front = least recently used.
    lru: Vec<Key>,
    bytes: usize,
    pub budget: usize,
}

impl Cache {
    pub fn new(budget: usize) -> Self {
        Self {
            map: HashMap::new(),
            lru: Vec::new(),
            bytes: 0,
            budget,
        }
    }

    pub fn contains(&self, k: &Key) -> bool {
        self.map.contains_key(k)
    }

    pub fn get(&mut self, k: &Key) -> Option<&Tex> {
        if self.map.contains_key(k) {
            self.touch(k);
        }
        self.map.get(k)
    }

    /// Peek without affecting LRU order.
    pub fn peek(&self, k: &Key) -> Option<&Tex> {
        self.map.get(k)
    }

    fn touch(&mut self, k: &Key) {
        if let Some(i) = self.lru.iter().position(|x| x == k) {
            let k = self.lru.remove(i);
            self.lru.push(k);
        }
    }

    /// Insert, then evict the least-recently-used entries until back inside
    /// budget. `protect` is never evicted — it holds what is on screen right now.
    pub fn insert(&mut self, k: Key, tex: Tex, protect: &[Key]) {
        if let Some(old) = self.map.insert(k, tex) {
            self.bytes -= old.bytes;
            if let Some(i) = self.lru.iter().position(|x| x == &k) {
                self.lru.remove(i);
            }
        }
        self.bytes += self.map[&k].bytes;
        self.lru.push(k);
        self.evict(protect);
    }

    fn evict(&mut self, protect: &[Key]) {
        let mut i = 0;
        while self.bytes > self.budget && i < self.lru.len() {
            let k = self.lru[i];
            if protect.contains(&k) {
                i += 1;
                continue;
            }
            self.lru.remove(i);
            if let Some(t) = self.map.remove(&k) {
                self.bytes -= t.bytes;
            }
        }
    }

    /// Drop everything belonging to an entry that no longer exists (R2).
    pub fn forget_id(&mut self, id: u64) {
        for rend in [Rendition::Jpg, Rendition::Arw] {
            let k = Key { id, rend };
            if let Some(t) = self.map.remove(&k) {
                self.bytes -= t.bytes;
            }
            if let Some(i) = self.lru.iter().position(|x| x == &k) {
                self.lru.remove(i);
            }
        }
    }

    /// Drop everything — used when a different folder is opened.
    pub fn clear(&mut self) {
        self.map.clear();
        self.lru.clear();
        self.bytes = 0;
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// How many frames of a rendition are warm — drives the R9 progress readout.
    pub fn warm_count(&self, rend: Rendition) -> usize {
        self.map.keys().filter(|k| k.rend == rend).count()
    }

    /// Frames that fit in the budget at the observed frame size. Used to size the
    /// prefetch window; the budget is still the real enforcement.
    pub fn capacity_frames(&self, frame_bytes: usize) -> usize {
        if frame_bytes == 0 {
            return 1;
        }
        (self.budget / frame_bytes).max(1)
    }
}
