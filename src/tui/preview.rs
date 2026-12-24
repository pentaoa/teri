//! One background read at a time. Keep only the latest selection while scrolling.
use super::msg_lines;
use crate::{model::Session, ops};
use ratatui::text::Line;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

// The session index is stable until the next scan. Wrapping depends on panel width.
type Key = (usize, u16);
type Lines = Vec<Line<'static>>;
const DELAY: Duration = Duration::from_millis(35);
const CAPACITY: usize = 16;

struct Job {
    cancel: Arc<AtomicBool>,
    handle: JoinHandle<Lines>,
}

#[derive(Default)]
pub(super) struct Preview {
    selected: Option<(Key, Instant)>,
    job: Option<Job>,
    cache: VecDeque<(Key, Lines)>,
}

impl Preview {
    pub fn clear(&mut self) {
        self.deselect();
        self.cache.clear();
    }

    pub fn deselect(&mut self) {
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.selected = None;
    }

    pub fn pending(&self) -> bool {
        self.selected
            .is_some_and(|(key, _)| self.cache.front().is_none_or(|(k, _)| *k != key))
    }

    pub fn get(&mut self, index: usize, s: &Session, width: u16) -> Option<&[Line<'static>]> {
        let key = (index, width);
        if self.selected.is_none_or(|(k, _)| k != key) {
            self.deselect();
            self.selected = Some((key, Instant::now()));
            if let Some(pos) = self.cache.iter().position(|(k, _)| *k == key) {
                let entry = self.cache.remove(pos).unwrap();
                self.cache.push_front(entry);
            }
        }
        if self.job.as_ref().is_some_and(|j| j.handle.is_finished()) {
            let job = self.job.take().unwrap();
            if !job.cancel.load(Ordering::Relaxed) {
                let lines = job.handle.join().unwrap_or_else(|_| vec![Line::raw("预览失败")]);
                self.cache.push_front((key, lines));
                self.cache.truncate(CAPACITY);
            }
        }
        if !self.pending() {
            return self.cache.front().map(|(_, lines)| lines.as_slice());
        }
        if self.job.is_none() && self.selected.is_some_and(|(_, since)| since.elapsed() >= DELAY) {
            let s = s.clone();
            let cancel = Arc::new(AtomicBool::new(false));
            let flag = cancel.clone();
            let handle = std::thread::spawn(move || {
                let cancelled = || flag.load(Ordering::Relaxed);
                match ops::tail(&s, 14, cancelled) {
                    Ok(msgs) if !cancelled() => msg_lines(s.client, &msgs, width as usize, 12, &HashSet::new()).0,
                    Ok(_) => vec![],
                    Err(e) => vec![Line::raw(format!("读取预览失败：{e}"))],
                }
            });
            self.job = Some(Job { cancel, handle });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Arch, Client, Meta};

    #[test]
    fn new_selection_discards_stale_work_and_reuses_only_matching_width() {
        let s = Session {
            client: Client::Claude,
            path: None,
            meta: Meta::default(),
            size: 0,
            mtime: 0,
            arch: Arch::Only,
            arch_size: 0,
        };
        let mut p = Preview::default();
        assert!(p.get(1, &s, 80).is_none());
        assert!(p.job.is_none());
        let cancel = Arc::new(AtomicBool::new(false));
        let handle = std::thread::spawn(|| vec![Line::raw("stale")]);
        p.job = Some(Job {
            cancel: cancel.clone(),
            handle,
        });
        p.cache.push_back(((2, 80), vec![Line::raw("current")]));
        assert_eq!(p.get(2, &s, 80).unwrap()[0].to_string(), "current");
        assert!(cancel.load(Ordering::Relaxed));
        assert!(!p.pending());
        assert!(p.get(2, &s, 90).is_none());
        assert!(p.pending());
        p.clear();
        assert!(p.get(2, &s, 80).is_none());
    }

    #[test]
    fn viewport_follows_navigation_and_resize() {
        use super::super::window_start;
        assert_eq!(window_start(200, 10, 10, 0), 1);
        assert_eq!(window_start(200, 10, 199, 0), 190);
        assert_eq!(window_start(200, 10, 1, 190), 1);
        assert_eq!(window_start(200, 30, 199, 190), 170);
        assert_eq!(window_start(3, 10, 2, 1), 0);
    }
}
