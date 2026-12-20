//! Visible-item thumbnail and preview decoding. Filesystem access stays on the workers.

use std::collections::{HashSet, VecDeque};
use std::future::poll_fn;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Condvar, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::task::{Poll, Waker};
use std::time::SystemTime;

use image::RgbaImage;
use nsh_core::element::ImageSrc;

const QUEUE_LIMIT: usize = 128;
const THUMB_BYTES: usize = 48 * 1024 * 1024;
const PREVIEW_BYTES: usize = 8 * 1280 * 960 * 4;

pub(crate) type FileStamp = Option<(SystemTime, u64)>;

pub(crate) fn file_stamp(path: &Path) -> FileStamp {
    let metadata = path.metadata().ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Source {
    File(PathBuf),
    Session(u64),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Request {
    source: Source,
    width: u32,
    height: u32,
    preview: bool,
}

#[derive(Clone)]
pub enum Thumb {
    Loading,
    Missing,
    Unavailable,
    Ready {
        src: ImageSrc,
        width: u32,
        height: u32,
    },
}

impl Thumb {
    fn bytes(&self) -> usize {
        match self {
            Self::Ready { width, height, .. } => *width as usize * *height as usize * 4,
            _ => 0,
        }
    }
}

struct Lru {
    items: VecDeque<(Request, FileStamp, Thumb)>,
    max_entries: usize,
    max_bytes: usize,
    bytes: usize,
}

impl Lru {
    fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            items: VecDeque::new(),
            max_entries,
            max_bytes,
            bytes: 0,
        }
    }

    fn get(&mut self, key: &Request) -> Option<(FileStamp, Thumb)> {
        let index = self
            .items
            .iter()
            .position(|(request, _, _)| request == key)?;
        let item = self.items.remove(index)?;
        let value = (item.1, item.2.clone());
        self.items.push_back(item);
        Some(value)
    }

    fn insert(&mut self, key: Request, stamp: FileStamp, value: Thumb) {
        self.forget(|request| request == &key);
        self.bytes += value.bytes();
        self.items.push_back((key, stamp, value));
        while self.items.len() > self.max_entries || self.bytes > self.max_bytes {
            if let Some((_, _, value)) = self.items.pop_front() {
                self.bytes -= value.bytes();
            }
        }
    }

    fn forget(&mut self, mut matches: impl FnMut(&Request) -> bool) {
        self.items.retain(|(request, _, value)| {
            if matches(request) {
                self.bytes -= value.bytes();
                false
            } else {
                true
            }
        });
    }
}

#[derive(Default)]
struct Queue {
    pending: VecDeque<Request>,
    in_flight: HashSet<Request>,
    stopped: bool,
}

impl Queue {
    fn enqueue(&mut self, key: Request) {
        if self.in_flight.contains(&key) {
            return;
        }
        self.pending.retain(|request| request != &key);
        self.pending.push_back(key);
        if self.pending.len() > QUEUE_LIMIT {
            self.pending.pop_front();
        }
    }
}

struct Shared {
    queue: Mutex<Queue>,
    work: Condvar,
    thumbs: Mutex<Lru>,
    previews: Mutex<Lru>,
    sessions: Mutex<VecDeque<(u64, Arc<RgbaImage>)>>,
    dirty: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl Shared {
    fn cache(&self, preview: bool) -> &Mutex<Lru> {
        if preview {
            &self.previews
        } else {
            &self.thumbs
        }
    }

    fn notify(&self) {
        self.dirty.store(true, Ordering::Release);
        let waker = self.waker.lock().unwrap().take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

struct Service {
    shared: Arc<Shared>,
    workers: OnceLock<()>,
}

impl Drop for Service {
    fn drop(&mut self) {
        self.shared.queue.lock().unwrap().stopped = true;
        self.shared.work.notify_all();
    }
}

#[derive(Clone)]
pub struct ThumbService(Arc<Service>);

impl Default for ThumbService {
    fn default() -> Self {
        Self(Arc::new(Service {
            shared: Arc::new(Shared {
                queue: Mutex::new(Queue::default()),
                work: Condvar::new(),
                thumbs: Mutex::new(Lru::new(200, THUMB_BYTES)),
                previews: Mutex::new(Lru::new(8, PREVIEW_BYTES)),
                sessions: Mutex::new(VecDeque::new()),
                dirty: AtomicBool::new(false),
                waker: Mutex::new(None),
            }),
            workers: OnceLock::new(),
        }))
    }
}

impl ThumbService {
    pub fn thumbnail(&self, path: &Path, width: u32, height: u32) -> Thumb {
        let bucket = |size: u32| size.clamp(1, 512).div_ceil(32) * 32;
        self.request(
            Source::File(path.to_owned()),
            bucket(width),
            bucket(height),
            false,
        )
    }

    pub fn probe(&self, path: &Path) -> Thumb {
        self.request(Source::File(path.to_owned()), 0, 0, false)
    }

    pub fn preview(&self, path: &Path) -> Thumb {
        self.request(Source::File(path.to_owned()), 1280, 960, true)
    }

    pub fn store_session_image(&self, id: u64, image: Arc<RgbaImage>) {
        self.forget_entry(id);
        let mut images = self.0.shared.sessions.lock().unwrap();
        images.push_back((id, image));
        while images.len() > 16
            || images
                .iter()
                .map(|(_, image)| image.as_raw().len())
                .sum::<usize>()
                > THUMB_BYTES
        {
            images.pop_front();
        }
    }

    pub fn session_image(&self, id: u64) -> Option<Arc<RgbaImage>> {
        self.0
            .shared
            .sessions
            .lock()
            .unwrap()
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, image)| image.clone())
    }

    pub fn get_session_thumb(&self, id: u64, preview: bool) -> Thumb {
        let (w, h) = if preview { (1280, 960) } else { (256, 160) };
        self.request(Source::Session(id), w, h, preview)
    }

    pub fn forget_entry(&self, id: u64) {
        let shared = &self.0.shared;
        shared
            .sessions
            .lock()
            .unwrap()
            .retain(|(key, _)| *key != id);
        let matches = |key: &Request| key.source == Source::Session(id);
        shared.thumbs.lock().unwrap().forget(matches);
        shared.previews.lock().unwrap().forget(matches);
    }

    fn request(&self, source: Source, width: u32, height: u32, preview: bool) -> Thumb {
        let shared = &self.0.shared;
        self.0.workers.get_or_init(|| {
            for index in 0..2 {
                let shared = shared.clone();
                if let Err(error) = std::thread::Builder::new()
                    .name(format!("sharex-history-thumb-{index}"))
                    .spawn(move || worker(&shared))
                {
                    log::warn!("could not start history image decoder: {error}");
                }
            }
        });
        let key = Request {
            source,
            width,
            height,
            preview,
        };
        let cached = shared.cache(preview).lock().unwrap().get(&key);
        // Recheck file stamps on the worker each time a visible cell requests the image.
        if cached.is_none() || matches!(key.source, Source::File(_)) {
            shared.queue.lock().unwrap().enqueue(key);
            shared.work.notify_one();
        }
        cached.map_or(Thumb::Loading, |(_, value)| value)
    }

    pub async fn changed(&self) {
        let shared = &self.0.shared;
        poll_fn(|cx| {
            let mut waker = shared.waker.lock().unwrap();
            if shared.dirty.swap(false, Ordering::AcqRel) {
                waker.take();
                Poll::Ready(())
            } else {
                *waker = Some(cx.waker().clone());
                Poll::Pending
            }
        })
        .await;
    }
}

fn worker(shared: &Shared) {
    loop {
        let key = {
            let queue = shared.queue.lock().unwrap();
            let mut queue = shared
                .work
                .wait_while(queue, |q| q.pending.is_empty() && !q.stopped)
                .unwrap();
            if queue.stopped {
                return;
            }
            let key = queue.pending.pop_back().unwrap();
            queue.in_flight.insert(key.clone());
            key
        };
        let stamp = match &key.source {
            Source::File(path) => file_stamp(path),
            Source::Session(_) => None,
        };
        let cache = shared.cache(key.preview);
        let current = cache
            .lock()
            .unwrap()
            .get(&key)
            .is_some_and(|(cached, _)| cached == stamp);
        if !current {
            let value = match &key.source {
                Source::File(_) if stamp.is_none() => Thumb::Missing,
                Source::File(_) if key.width == 0 => Thumb::Unavailable,
                Source::File(path) => image::ImageReader::open(path)
                    .ok()
                    .and_then(|reader| reader.with_guessed_format().ok())
                    .and_then(|reader| reader.decode().ok())
                    .map_or(Thumb::Unavailable, |image| {
                        to_thumb(&image.into_rgba8(), &key)
                    }),
                Source::Session(id) => {
                    let image = shared
                        .sessions
                        .lock()
                        .unwrap()
                        .iter()
                        .find(|(key, _)| key == id)
                        .map(|(_, image)| image.clone());
                    image.map_or(Thumb::Unavailable, |image| to_thumb(&image, &key))
                }
            };
            cache.lock().unwrap().insert(key.clone(), stamp, value);
        }
        shared.queue.lock().unwrap().in_flight.remove(&key);
        if !current {
            shared.notify();
        }
    }
}

fn to_thumb(image: &RgbaImage, key: &Request) -> Thumb {
    let resized = if image.width() > key.width || image.height() > key.height {
        let scale = (key.width as f64 / image.width() as f64)
            .min(key.height as f64 / image.height() as f64);
        image::imageops::thumbnail(
            image,
            (image.width() as f64 * scale).round().max(1.0) as u32,
            (image.height() as f64 * scale).round().max(1.0) as u32,
        )
    } else {
        image.clone()
    };
    let (width, height) = resized.dimensions();
    Thumb::Ready {
        src: ImageSrc::rgba(width, height, Arc::from(resized.into_raw())),
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> Request {
        Request {
            source: Source::File(name.into()),
            width: 80,
            height: 60,
            preview: false,
        }
    }

    #[test]
    fn newest_visible_request_runs_first_and_queue_is_bounded() {
        let mut queue = Queue::default();
        for index in 0..QUEUE_LIMIT + 1 {
            queue.enqueue(key(&index.to_string()));
        }
        assert_eq!(queue.pending.len(), QUEUE_LIMIT);
        assert_eq!(queue.pending.front(), Some(&key("1")));
        queue.enqueue(key("2"));
        assert_eq!(queue.pending.pop_back(), Some(key("2")));
        assert_eq!(
            queue.pending.pop_back(),
            Some(key(&QUEUE_LIMIT.to_string()))
        );
    }

    #[test]
    fn cache_evicts_by_count_and_bytes_in_access_order() {
        let mut cache = Lru::new(2, 64);
        let insert = |cache: &mut Lru, name, size| {
            cache.insert(
                key(name),
                None,
                Thumb::Ready {
                    src: ImageSrc::rgba(size, 1, vec![0; size as usize * 4]),
                    width: size,
                    height: 1,
                },
            );
        };
        insert(&mut cache, "a", 4);
        insert(&mut cache, "b", 4);
        assert!(cache.get(&key("a")).is_some());
        insert(&mut cache, "c", 4);
        assert!(cache.get(&key("b")).is_none());
        insert(&mut cache, "d", 16);
        assert_eq!(cache.items.len(), 1);
        assert_eq!(cache.bytes, 64);
    }

    #[test]
    fn file_stamp_changes_on_modify_delete_and_restore() {
        let path = std::env::temp_dir().join(format!("sharex-thumb-stamp-{}", std::process::id()));
        std::fs::write(&path, b"original").unwrap();
        let before = file_stamp(&path);
        std::fs::write(&path, b"replacement").unwrap();
        let replaced = file_stamp(&path);
        assert_ne!(before, replaced);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(file_stamp(&path), None);
        std::fs::write(&path, b"restored image").unwrap();
        assert_ne!(file_stamp(&path), replaced);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn thumbnail_fits_without_stretching_or_enlarging() {
        assert!(matches!(
            to_thumb(&RgbaImage::new(400, 200), &key("a")),
            Thumb::Ready {
                width: 80,
                height: 40,
                ..
            }
        ));
        assert!(matches!(
            to_thumb(&RgbaImage::new(40, 20), &key("a")),
            Thumb::Ready {
                width: 40,
                height: 20,
                ..
            }
        ));
    }
}
