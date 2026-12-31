//! Bounded-RAM chunk ring buffer with pinned MKV head/tail seek regions for large HTTP 4K streams.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;

/// Step-down chunk sizes used when global RAM budget is constrained.
pub const RING_CHUNK_STEP_DOWNS: &[usize] = &[
    4 * 1024 * 1024,
    2 * 1024 * 1024,
    1024 * 1024,
    512 * 1024,
    256 * 1024,
    64 * 1024,
];

/// Pinned byte window at the start & end of large MKV files so Cue/index seeks stay instant.
pub const DEFAULT_MKV_PIN_BYTES: u64 = 2 * 1024 * 1024;

/// Global bounded RAM accounting shared across all active HTTP Range ring buffers.
#[derive(Debug)]
pub struct GlobalBufferBudget {
    cap: AtomicUsize,
    allocated: AtomicUsize,
}

impl GlobalBufferBudget {
    pub fn new(cap_bytes: usize) -> Self {
        Self {
            cap: AtomicUsize::new(cap_bytes.max(1024 * 1024)),
            allocated: AtomicUsize::new(0),
        }
    }

    pub fn cap(&self) -> usize {
        self.cap.load(Ordering::Relaxed)
    }

    pub fn allocated(&self) -> usize {
        self.allocated.load(Ordering::Relaxed)
    }

    pub fn try_reserve(&self, bytes: usize) -> bool {
        let cap = self.cap();
        let mut cur = self.allocated.load(Ordering::Relaxed);
        loop {
            let next = cur.saturating_add(bytes);
            if next > cap {
                return false;
            }
            match self.allocated.compare_exchange_weak(
                cur,
                next,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(actual) => cur = actual,
            }
        }
    }

    pub fn release(&self, bytes: usize) {
        let _ = self
            .allocated
            .fetch_update(Ordering::AcqRel, Ordering::Relaxed, |cur| {
                Some(cur.saturating_sub(bytes))
            });
    }
}

/// Chooses the largest chunk size that fits in `remaining_budget`.
pub fn select_chunk_size(remaining_budget: usize) -> usize {
    for &size in RING_CHUNK_STEP_DOWNS {
        if remaining_budget >= size {
            return size;
        }
    }
    *RING_CHUNK_STEP_DOWNS.last().unwrap_or(&65_536)
}

/// Bounded in-memory byte-range store that pins MKV head/tail chunks against LRU/FIFO eviction.
pub struct RangeRingBuffer {
    total_len: u64,
    pin_bytes: u64,
    budget: Arc<GlobalBufferBudget>,
    chunks: Mutex<BTreeMap<u64, Bytes>>,
}

impl RangeRingBuffer {
    pub fn new(total_len: u64, budget: Arc<GlobalBufferBudget>) -> Self {
        Self {
            total_len,
            pin_bytes: DEFAULT_MKV_PIN_BYTES.min(total_len / 4),
            budget,
            chunks: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn total_len(&self) -> u64 {
        self.total_len
    }

    pub fn is_pinned(&self, offset: u64, len: usize) -> bool {
        if self.pin_bytes == 0 {
            return false;
        }
        let end = offset.saturating_add(len as u64);
        offset < self.pin_bytes || end > self.total_len.saturating_sub(self.pin_bytes)
    }

    /// Inserts `data` at `offset`, evicting unpinned chunks farthest behind `playhead` when over budget.
    pub fn insert(&self, offset: u64, data: Bytes, playhead: u64) -> bool {
        let needed = data.len();
        if needed == 0 {
            return true;
        }
        let mut map = match self.chunks.lock() {
            Ok(m) => m,
            Err(_) => return false,
        };
        if let Some(prev) = map.insert(offset, data.clone()) {
            self.budget.release(prev.len());
        }
        if !self.budget.try_reserve(needed) {
            let mut candidates: Vec<(u64, usize, u64)> = map
                .iter()
                .filter(|(&off, b)| off != offset && !self.is_pinned(off, b.len()))
                .map(|(&off, b)| {
                    let dist = playhead.abs_diff(off);
                    (off, b.len(), dist)
                })
                .collect();
            // Evict farthest-from-playhead unpinned chunks first.
            candidates.sort_by_key(|b| std::cmp::Reverse(b.2));
            for (evict_off, evict_len, _) in candidates {
                if let Some(removed) = map.remove(&evict_off) {
                    self.budget.release(removed.len());
                    if self.budget.try_reserve(needed) {
                        return true;
                    }
                }
                let _ = evict_len;
            }
            // Still over budget — roll back this insert so budget stays strictly respected.
            map.remove(&offset);
            return false;
        }
        true
    }

    /// Reads a cached slice covering `offset` if present.
    pub fn read_at(&self, offset: u64, max_len: usize) -> Option<Bytes> {
        let map = self.chunks.lock().ok()?;
        let (&start, chunk) = map.range(..=offset).next_back()?;
        let end = start.saturating_add(chunk.len() as u64);
        if offset >= end {
            return None;
        }
        let rel = (offset - start) as usize;
        let take = max_len.min(chunk.len() - rel);
        Some(chunk.slice(rel..rel + take))
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.lock().map(|m| m.len()).unwrap_or(0)
    }
}

impl Drop for RangeRingBuffer {
    fn drop(&mut self) {
        if let Ok(mut map) = self.chunks.lock() {
            for (_, chunk) in map.iter() {
                self.budget.release(chunk.len());
            }
            map.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GlobalBufferBudget, RangeRingBuffer};
    use bytes::Bytes;
    use std::sync::Arc;

    #[test]
    fn enforces_budget_pins_head_and_releases_on_drop() {
        let budget = Arc::new(GlobalBufferBudget::new(1024 * 1024));
        {
            let ring = RangeRingBuffer::new(100 * 1024 * 1024, Arc::clone(&budget));
            let half_mb = Bytes::from(vec![1u8; 512 * 1024]);
            assert!(ring.insert(0, half_mb.clone(), 0)); // pinned head
            assert!(ring.insert(10 * 1024 * 1024, half_mb.clone(), 10 * 1024 * 1024));
            assert_eq!(budget.allocated(), 1024 * 1024);

            // Inserting a third 512 KiB chunk evicts the unpinned middle chunk, keeping head pinned.
            assert!(ring.insert(50 * 1024 * 1024, half_mb, 50 * 1024 * 1024));
            assert!(ring.read_at(0, 16).is_some(), "pinned MKV head must survive eviction");
            assert!(ring.read_at(10 * 1024 * 1024, 16).is_none(), "old unpinned chunk evicted");
            assert!(ring.read_at(50 * 1024 * 1024, 16).is_some());
            assert_eq!(budget.allocated(), 1024 * 1024);
        }
        assert_eq!(budget.allocated(), 0, "Drop must release all reserved budget");
    }
}
