//! Background filmstrip thumbnail cache ported from `omacom/omacut` (`src/thumbprovider.{h,cpp}`).
//!
//! Decodes filmstrip frames off the UI thread on up to 3 worker threads, bounded by a 48 MiB
//! pixel budget with LRU eviction and generation-based cancellation.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::thread;

use nsh_core::element::ImageSrc;

use crate::ffmpeg;

pub const DEFAULT_THUMB_HEIGHT: u32 = 140;
const MAX_CACHE_BYTES: usize = 48 * 1024 * 1024;
const WORKER_COUNT: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ThumbKey {
    pub source_key: u64,
    pub time_ms: u64,
    pub height: u32,
}

struct CacheEntry {
    src: ImageSrc,
    width: u32,
    height: u32,
    bytes: usize,
}

struct ThumbJob {
    key: ThumbKey,
    path: PathBuf,
    ffmpeg: PathBuf,
    generation: u64,
}

struct Inner {
    paths: HashMap<u64, PathBuf>,
    cache: HashMap<ThumbKey, CacheEntry>,
    lru: VecDeque<ThumbKey>,
    cache_bytes: usize,
    in_flight: HashSet<ThumbKey>,
    queue: VecDeque<ThumbJob>,
    generation: u64,
    stopping: bool,
}

struct Shared {
    inner: Mutex<Inner>,
    cond: Condvar,
    version: AtomicU64,
    stop_flag: AtomicBool,
}

/// Thread-safe filmstrip thumbnail extractor and bounded cache.
#[derive(Clone)]
pub struct ThumbCache {
    shared: Arc<Shared>,
    workers: Arc<Mutex<Vec<thread::JoinHandle<()>>>>,
}

impl Default for ThumbCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ThumbCache {
    pub fn new() -> Self {
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                paths: HashMap::new(),
                cache: HashMap::new(),
                lru: VecDeque::new(),
                cache_bytes: 0,
                in_flight: HashSet::new(),
                queue: VecDeque::new(),
                generation: 1,
                stopping: false,
            }),
            cond: Condvar::new(),
            version: AtomicU64::new(0),
            stop_flag: AtomicBool::new(false),
        });

        let mut handles = Vec::with_capacity(WORKER_COUNT);
        for idx in 0..WORKER_COUNT {
            let shared_worker = Arc::clone(&shared);
            let handle = thread::Builder::new()
                .name(format!("video-editor-thumb-{idx}"))
                .spawn(move || worker_loop(shared_worker))
                .expect("spawn thumb worker");
            handles.push(handle);
        }

        Self {
            shared,
            workers: Arc::new(Mutex::new(handles)),
        }
    }

    /// Registers a source video under a unique, never-reused `source_key`.
    pub fn set_video(&self, source_key: u64, path: PathBuf) {
        let mut inner = self.shared.inner.lock().unwrap();
        inner.paths.insert(source_key, path);
    }

    /// Bumps the generation and drops queued stale requests (in-flight workers abort on check).
    pub fn cancel_pending(&self) {
        let mut inner = self.shared.inner.lock().unwrap();
        inner.generation = inner.generation.wrapping_add(1);
        let drained: Vec<_> = inner.queue.drain(..).collect();
        for job in drained {
            inner.in_flight.remove(&job.key);
        }
    }

    /// Bumped whenever a new thumbnail lands in the cache.
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Relaxed)
    }

    /// Returns a cached thumbnail `(src, width, height)` if ready; otherwise queues extraction.
    pub fn request(
        &self,
        source_key: u64,
        time_ms: u64,
        height: u32,
        ffmpeg: &Path,
    ) -> Option<(ImageSrc, u32, u32)> {
        let key = ThumbKey { source_key, time_ms, height };
        let mut inner = self.shared.inner.lock().unwrap();
        if let Some(entry) = inner.cache.get(&key) {
            let res = (entry.src.clone(), entry.width, entry.height);
            touch_lru(&mut inner.lru, key);
            return Some(res);
        }
        if inner.in_flight.contains(&key) {
            return None;
        }
        let path = inner.paths.get(&source_key)?.clone();
        let generation = inner.generation;
        inner.in_flight.insert(key);
        inner.queue.push_back(ThumbJob {
            key,
            path,
            ffmpeg: ffmpeg.to_path_buf(),
            generation,
        });
        self.shared.cond.notify_one();
        None
    }

    /// Inserts a pre-decoded frame directly (useful for tests).
    #[cfg(test)]
    pub fn insert_for_test(&self, key: ThumbKey, img: image::RgbaImage) {
        let (w, h) = (img.width(), img.height());
        let bytes = img.as_raw().len();
        let src = ImageSrc::rgba(w, h, img.into_raw());
        let mut inner = self.shared.inner.lock().unwrap();
        insert_bounded(&mut inner, key, src, w, h, bytes);
        self.shared.version.fetch_add(1, Ordering::Relaxed);
    }

    /// Stops all worker threads cleanly.
    pub fn shutdown(&self) {
        self.shared.stop_flag.store(true, Ordering::Relaxed);
        {
            let mut inner = self.shared.inner.lock().unwrap();
            inner.stopping = true;
            inner.queue.clear();
            inner.in_flight.clear();
        }
        self.shared.cond.notify_all();
        let handles: Vec<_> = self.workers.lock().unwrap().drain(..).collect();
        for h in handles {
            let _ = h.join();
        }
    }
}

fn touch_lru(lru: &mut VecDeque<ThumbKey>, key: ThumbKey) {
    if let Some(pos) = lru.iter().position(|&k| k == key) {
        lru.remove(pos);
    }
    lru.push_back(key);
}

fn insert_bounded(inner: &mut Inner, key: ThumbKey, src: ImageSrc, width: u32, height: u32, bytes: usize) {
    if let Some(old) = inner.cache.remove(&key) {
        inner.cache_bytes = inner.cache_bytes.saturating_sub(old.bytes);
    }
    inner.cache.insert(key, CacheEntry { src, width, height, bytes });
    inner.cache_bytes = inner.cache_bytes.saturating_add(bytes);
    touch_lru(&mut inner.lru, key);

    while inner.cache_bytes > MAX_CACHE_BYTES && inner.lru.len() > 1 {
        if let Some(evict) = inner.lru.pop_front()
            && let Some(entry) = inner.cache.remove(&evict)
        {
            inner.cache_bytes = inner.cache_bytes.saturating_sub(entry.bytes);
        }
    }
}

fn worker_loop(shared: Arc<Shared>) {
    loop {
        let job = {
            let mut inner = shared.inner.lock().unwrap();
            while inner.queue.is_empty() && !inner.stopping {
                inner = shared.cond.wait(inner).unwrap();
            }
            if inner.stopping {
                return;
            }
            inner.queue.pop_front()
        };

        let Some(job) = job else {
            continue;
        };

        let stale = {
            let inner = shared.inner.lock().unwrap();
            inner.stopping || inner.generation != job.generation
        };
        if stale {
            let mut inner = shared.inner.lock().unwrap();
            inner.in_flight.remove(&job.key);
            continue;
        }

        let time_sec = (job.key.time_ms as f64) / 1000.0;
        let img = ffmpeg::thumbnail(
            &job.ffmpeg,
            &job.path,
            time_sec,
            job.key.height,
            Some(&shared.stop_flag),
        );

        let mut bumped = false;
        {
            let mut inner = shared.inner.lock().unwrap();
            inner.in_flight.remove(&job.key);
            if !inner.stopping
                && inner.generation == job.generation
                && let Some(rgba) = img
            {
                let (w, h) = (rgba.width(), rgba.height());
                let bytes = rgba.as_raw().len();
                let src = ImageSrc::rgba(w, h, rgba.into_raw());
                insert_bounded(&mut inner, job.key, src, w, h, bytes);
                bumped = true;
            }
        }
        if bumped {
            shared.version.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_returns_inserted_thumbnail_and_bumps_version() {
        let cache = ThumbCache::new();
        let key = ThumbKey {
            source_key: 1,
            time_ms: 1000,
            height: 90,
        };
        let img = image::RgbaImage::new(16, 9);
        assert_eq!(cache.version(), 0);
        cache.insert_for_test(key, img);
        assert_eq!(cache.version(), 1);
        let dummy_ff = PathBuf::from("ffmpeg");
        assert!(cache.request(1, 1000, 90, &dummy_ff).is_some());
        cache.shutdown();
    }
}
