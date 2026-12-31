//! Share work on each cache file. Keep speculative work out of the foreground queue.
use std::collections::HashMap;
#[cfg(any(feature = "desktop", test))]
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

// Cover both sides of the filmstrip and several rows of a typical grid.
// An evicted path can always be requested by a visible tile.
#[cfg(any(feature = "desktop", test))]
const PREFETCH_LIMIT: usize = 96;

#[derive(Default)]
pub(crate) struct ThumbnailJobs {
    active: Mutex<HashMap<PathBuf, watch::Sender<()>>>,
    #[cfg(any(feature = "desktop", test))]
    prefetch: Mutex<Prefetch>,
}

#[cfg(any(feature = "desktop", test))]
#[derive(Default)]
struct Prefetch {
    paths: VecDeque<String>,
    workers: usize,
}

pub(crate) enum Request {
    Start(ThumbnailJob),
    Wait(watch::Receiver<()>),
}

pub(crate) struct ThumbnailJob {
    jobs: Arc<ThumbnailJobs>,
    path: PathBuf,
}

impl Drop for ThumbnailJob {
    fn drop(&mut self) {
        // The entry owns the only sender. Removing it closes the channel for
        // every subscriber, even on a failed decode or a deferred RAW fallback.
        if let Ok(mut active) = self.jobs.active.lock() {
            active.remove(&self.path);
        }
    }
}

impl ThumbnailJobs {
    pub fn request(self: &Arc<Self>, path: &Path) -> Result<Request, String> {
        let mut active = self.active.lock().map_err(|_| "Thumbnail job lock error")?;
        if let Some(sender) = active.get(path) {
            return Ok(Request::Wait(sender.subscribe()));
        }

        let (sender, _) = watch::channel(());
        active.insert(path.to_owned(), sender);
        Ok(Request::Start(ThumbnailJob {
            jobs: Arc::clone(self),
            path: path.to_owned(),
        }))
    }

    /// Return only the number of additional workers this batch needs.
    #[cfg(any(feature = "desktop", test))]
    pub fn enqueue(&self, paths: Vec<String>, pool_size: usize) -> Result<usize, String> {
        let mut queue = self
            .prefetch
            .lock()
            .map_err(|_| "Thumbnail queue lock error")?;
        for path in paths {
            if queue.paths.len() == PREFETCH_LIMIT {
                queue.paths.pop_front();
            }
            queue.paths.push_back(path);
        }

        // Reserve at least half the pool for visible requests. A one-thread
        // fallback pool can still serve visible tiles without prefetching.
        let available = (pool_size / 2).min(2).saturating_sub(queue.workers);
        let added = available.min(queue.paths.len());
        queue.workers += added;
        Ok(added)
    }

    #[cfg(any(feature = "desktop", test))]
    pub fn next_prefetch(&self) -> Option<String> {
        let mut queue = self.prefetch.lock().ok()?;
        let next = queue.paths.pop_front();
        if next.is_none() {
            queue.workers -= 1;
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_for_a_missing_thumbnail_ends_even_without_a_written_file() {
        let jobs = Arc::new(ThumbnailJobs::default());
        let path = Path::new("deferred.jpg");
        let Request::Start(job) = jobs.request(path).unwrap() else {
            panic!()
        };
        let Request::Wait(first) = jobs.request(path).unwrap() else {
            panic!()
        };
        let Request::Wait(second) = jobs.request(path).unwrap() else {
            panic!()
        };
        assert!(matches!(first.has_changed(), Ok(false)));
        drop(job);
        assert!(first.has_changed().is_err());
        assert!(second.has_changed().is_err());
        assert!(matches!(jobs.request(path), Ok(Request::Start(_))));
    }

    #[test]
    fn a_burst_of_prefetch_keeps_recent_paths_and_leaves_foreground_capacity() {
        let jobs = ThumbnailJobs::default();
        let mut workers = 0;
        for batch in 0..24 {
            let paths = (0..10).map(|i| (batch * 10 + i).to_string()).collect();
            workers += jobs.enqueue(paths, 4).unwrap();
        }
        assert_eq!(workers, 2);
        for n in (240 - PREFETCH_LIMIT)..240 {
            assert_eq!(jobs.next_prefetch(), Some(n.to_string()));
        }
        for _ in 0..workers {
            assert!(jobs.next_prefetch().is_none());
        }
        assert_eq!(jobs.enqueue(vec!["a".into(), "b".into()], 2).unwrap(), 1);
    }
}
