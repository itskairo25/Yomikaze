// the updates feed: new chapters of the series in the library. the library is checked every few
// hours while the app runs, or when asked, one series at a time so the site isn't flooded.
// weebcentral chapter ids are ulids, they sort by when the chapter was added, so a series only
// needs the newest id seen so far to tell which chapters are new.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use egui::Context;
use poll_promise::Promise;
use serde::{Deserialize, Serialize};

use crate::model::{Chapter, now};

// how often the library is checked by itself
pub const INTERVAL_SECS: i64 = 6 * 60 * 60;
const MAX_ENTRIES: usize = 400;
// a pause between series, the site is asked one page at a time
const PAUSE_MS: u64 = 700;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FeedEntry {
    pub manga_id: String,
    pub title: String,
    pub chapter: Chapter,
    // when the app noticed it, unix seconds
    pub found_at: i64,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    entries: Vec<FeedEntry>,
    // newest chapter id seen for each series
    known: HashMap<String, String>,
    // entries found after this were not looked at yet
    seen_at: i64,
}

fn path() -> PathBuf {
    crate::store::data_dir().join("feed.json")
}

pub struct CheckResult {
    lists: Vec<(String, String, Result<Vec<Chapter>, String>)>,
}

pub struct Feed {
    saved: Saved,
    job: Option<Promise<CheckResult>>,
    done: Arc<AtomicUsize>,
    total: usize,
}

impl Feed {
    pub fn load() -> Self {
        let saved = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { saved, job: None, done: Arc::new(AtomicUsize::new(0)), total: 0 }
    }

    fn save(&self) {
        if let Ok(bytes) = serde_json::to_vec(&self.saved) {
            let tmp = path().with_extension("tmp");
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, path());
            }
        }
    }

    pub fn entries(&self) -> &[FeedEntry] {
        &self.saved.entries
    }

    // new chapters the user hasn't looked at yet
    pub fn unseen(&self) -> usize {
        self.saved.entries.iter().filter(|e| e.found_at > self.saved.seen_at).count()
    }

    pub fn seen_at(&self) -> i64 {
        self.saved.seen_at
    }

    pub fn mark_seen(&mut self) {
        if self.unseen() > 0 {
            self.saved.seen_at = now();
            self.save();
        }
    }

    pub fn clear(&mut self) {
        self.saved.entries.clear();
        self.save();
    }

    pub fn checking(&self) -> Option<(usize, usize)> {
        self.job.as_ref().map(|_| (self.done.load(Ordering::Relaxed), self.total))
    }

    // series: (manga id, title). imported series are skipped, they only change by importing.
    pub fn start(&mut self, ctx: &Context, series: Vec<(String, String)>) {
        if self.job.is_some() {
            return;
        }
        let series: Vec<(String, String)> = series.into_iter().filter(|(id, _)| crate::source::has_updates(id)).collect();
        self.total = series.len();
        self.done.store(0, Ordering::Relaxed);
        let done = self.done.clone();
        crate::log::info(format!("checking {} series for new chapters", series.len()));
        self.job = Some(crate::app::spawn(ctx, move || {
            let mut lists = Vec::new();
            for (index, (id, title)) in series.into_iter().enumerate() {
                if index > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(PAUSE_MS));
                }
                let result = if crate::net::is_online() { crate::source::chapters(&id) } else { Err("offline".to_string()) };
                lists.push((id, title, result));
                done.fetch_add(1, Ordering::Relaxed);
            }
            CheckResult { lists }
        }));
    }

    // call every frame, returns how many new chapters a finished check found
    pub fn poll(&mut self) -> Option<usize> {
        let finished = self.job.as_ref().is_some_and(|job| job.ready().is_some());
        if !finished {
            return None;
        }
        let job = self.job.take()?;
        let result = job.block_and_take();
        let mut found = 0;
        let mut failed = 0;
        for (manga_id, title, list) in result.lists {
            let Ok(list) = list else {
                failed += 1;
                continue;
            };
            if list.is_empty() {
                continue;
            }
            found += self.merge(&manga_id, &title, &list);
            crate::store::catalog::save(&crate::store::catalog::chapters_name(&manga_id), &list);
        }
        self.save();
        crate::log::info(format!("update check done: {found} new chapters, {failed} series failed"));
        Some(found)
    }

    // records the chapters newer than the newest one seen before. the first look at a series
    // only remembers where it is, the chapters already out aren't news.
    fn merge(&mut self, manga_id: &str, title: &str, list: &[Chapter]) -> usize {
        let Some(newest) = list.iter().map(|c| c.id.as_str()).max() else { return 0 };
        let newest = newest.to_string();
        let Some(known) = self.saved.known.get(manga_id).cloned() else {
            self.saved.known.insert(manga_id.to_string(), newest);
            return 0;
        };
        let mut fresh: Vec<&Chapter> = list.iter().filter(|c| c.id.as_str() > known.as_str()).collect();
        // oldest first, so the newest ends up on top
        fresh.sort_by(|a, b| a.id.cmp(&b.id));
        let time = now();
        for chapter in &fresh {
            if self.saved.entries.iter().any(|e| e.chapter.id == chapter.id) {
                continue;
            }
            self.saved.entries.insert(0, FeedEntry { manga_id: manga_id.to_string(), title: title.to_string(), chapter: (*chapter).clone(), found_at: time });
        }
        self.saved.entries.truncate(MAX_ENTRIES);
        if newest > known {
            self.saved.known.insert(manga_id.to_string(), newest);
        }
        fresh.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(id: &str) -> Chapter {
        Chapter { id: id.to_string(), name: format!("Chapter {id}"), date: None }
    }

    #[test]
    fn only_chapters_after_the_first_look_are_news() {
        let mut feed = Feed { saved: Saved::default(), job: None, done: Arc::new(AtomicUsize::new(0)), total: 0 };
        // the first look remembers where the series is
        assert_eq!(feed.merge("M", "Manga", &[chapter("01A"), chapter("01B")]), 0);
        assert!(feed.entries().is_empty());
        // nothing new
        assert_eq!(feed.merge("M", "Manga", &[chapter("01A"), chapter("01B")]), 0);
        // two new chapters, newest on top
        assert_eq!(feed.merge("M", "Manga", &[chapter("01D"), chapter("01C"), chapter("01B"), chapter("01A")]), 2);
        let ids: Vec<&str> = feed.entries().iter().map(|e| e.chapter.id.as_str()).collect();
        assert_eq!(ids, vec!["01D", "01C"]);
        assert_eq!(feed.unseen(), 2);
        feed.saved.seen_at = now() + 1;
        assert_eq!(feed.unseen(), 0);
        // seen again, not added twice
        assert_eq!(feed.merge("M", "Manga", &[chapter("01D"), chapter("01C")]), 0);
        assert_eq!(feed.entries().len(), 2);
    }
}
