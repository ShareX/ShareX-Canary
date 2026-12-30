//! The last desktop wallpaper lookup, for the systems where a lookup runs the desktop's command-line tools (Linux and
//! macOS) and can take seconds: the editor asks on its UI thread when the Background panel opens or the Wallpaper
//! mode is picked, so it gets the last answer at once while a fresh lookup runs on a thread of its own for the next
//! time. Only the first lookup, before the prewarm has finished, waits, as the C# lookup always does.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::DesktopWallpaper;

/// The last answer (`None` until a lookup has finished), and whether a lookup is running.
pub(crate) struct Cache {
    last: Mutex<Option<Option<DesktopWallpaper>>>,
    running: AtomicBool,
}

impl Cache {
    pub(crate) const fn new() -> Self {
        Cache {
            last: Mutex::new(None),
            running: AtomicBool::new(false),
        }
    }

    fn store(&self, found: Option<DesktopWallpaper>) {
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(found);
    }

    fn cached(&self) -> Option<Option<DesktopWallpaper>> {
        self.last.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Runs `lookup` on a thread of its own and keeps its answer, unless one is already running.
    pub(crate) fn refresh(&'static self, lookup: fn() -> Option<DesktopWallpaper>) {
        if self.running.swap(true, Ordering::AcqRel) {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("wallpaper-lookup".into())
            .spawn(move || {
                self.store(lookup());
                self.running.store(false, Ordering::Release);
            });
        if spawned.is_err() {
            self.running.store(false, Ordering::Release);
        }
    }

    /// The last answer, with a fresh lookup started for the next call; the first call looks up and waits.
    pub(crate) fn get(
        &'static self,
        lookup: fn() -> Option<DesktopWallpaper>,
    ) -> Option<DesktopWallpaper> {
        if let Some(last) = self.cached() {
            self.refresh(lookup);
            return last;
        }
        let found = lookup();
        self.store(found.clone());
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WallpaperLayout;
    use std::sync::atomic::AtomicUsize;

    static CALLS: AtomicUsize = AtomicUsize::new(0);

    fn counted() -> Option<DesktopWallpaper> {
        let n = CALLS.fetch_add(1, Ordering::SeqCst);
        Some(DesktopWallpaper {
            path: format!("/w/{n}.png").into(),
            layout: WallpaperLayout::Fill,
        })
    }

    #[test]
    fn the_last_answer_is_served_while_a_fresh_one_is_looked_up() {
        static CACHE: Cache = Cache::new();
        // The first call waits for its lookup.
        assert_eq!(
            CACHE.get(counted).unwrap().path,
            std::path::PathBuf::from("/w/0.png")
        );
        // The next one answers from the cache and refreshes it in the background.
        assert_eq!(
            CACHE.get(counted).unwrap().path,
            std::path::PathBuf::from("/w/0.png")
        );
        let start = std::time::Instant::now();
        while CACHE.running.load(Ordering::Acquire) && start.elapsed().as_secs() < 5 {
            std::thread::yield_now();
        }
        assert_eq!(
            CACHE.get(counted).unwrap().path,
            std::path::PathBuf::from("/w/1.png")
        );
    }
}
