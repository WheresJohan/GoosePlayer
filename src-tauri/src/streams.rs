//! Link-helper results (K2.3) stay in Rust.
//!
//! The page gets metadata and an opaque job id; it never receives a stream
//! address or option text. `mpv_load_stream` builds the `loadfile` from this
//! registry, so a page that is talked into loading something cannot put a
//! guessed URL or a per-file option into mpv.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug)]
pub struct Chapter {
    pub start: f64,
    pub title: String,
}

#[derive(Clone, Debug)]
pub struct StreamFormat {
    pub height: Option<u32>,
    pub video: String,
    pub audio: Option<String>,
    pub headers: Vec<(String, String)>,
    /// Unix seconds from which the site serves both addresses; 0 is at once.
    pub ready_at: u64,
}

#[derive(Clone, Debug)]
pub struct Job {
    pub title: String,
    pub formats: Vec<StreamFormat>,
    pub is_live: bool,
    /// The page URL this job was resolved from (used to release a cleared
    /// source's suppression when playback starts).
    pub source: String,
}

fn jobs() -> &'static Mutex<HashMap<String, Job>> {
    static JOBS: OnceLock<Mutex<HashMap<String, Job>>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn allowed_subtitles() -> &'static Mutex<Vec<String>> {
    static URLS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    URLS.get_or_init(|| Mutex::new(Vec::new()))
}

fn job_order() -> &'static Mutex<Vec<String>> {
    static ORDER: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    ORDER.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn store(job: Job) -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = format!(
        "job-{}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );
    let mut map = jobs().lock().unwrap_or_else(|p| p.into_inner());
    let mut order = job_order().lock().unwrap_or_else(|p| p.into_inner());
    // CR-N12: a long session must not grow without bounds; the oldest job goes.
    if order.len() >= 32 {
        if let Some(oldest) = order.first().cloned() {
            map.remove(&oldest);
        }
    }
    order.push(id.clone());
    if order.len() > 32 {
        order.remove(0);
    }
    map.insert(id.clone(), job);
    id
}

pub fn get(id: &str) -> Option<Job> {
    jobs()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(id)
        .cloned()
}

/// An `https` address may become a subtitle only when a link-helper answer
/// named it. Added for K2; local subtitle files are checked by the caller.
pub fn allows_subtitle(target: &str) -> bool {
    target.starts_with("https://")
        && allowed_subtitles()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .any(|item| item == target)
}

/// Choose the best format at or below a height; a live stream has no height,
/// so the first entry wins there. Mixed audio+video beats a pair when both
/// fit, because it needs no second stream.
pub fn choose(job: &Job, height: Option<u32>) -> Option<StreamFormat> {
    let limit = height.unwrap_or(u32::MAX);
    let mut candidates: Vec<&StreamFormat> = job
        .formats
        .iter()
        .filter(|f| f.height.map(|h| h <= limit).unwrap_or(true))
        .collect();
    if candidates.is_empty() {
        candidates = job.formats.iter().collect();
    }
    candidates.sort_by(|a, b| {
        let a_muxed = a.audio.is_none();
        let b_muxed = b.audio.is_none();
        b.height
            .unwrap_or(0)
            .cmp(&a.height.unwrap_or(0))
            .then_with(|| b_muxed.cmp(&a_muxed))
    });
    candidates.first().map(|f| (*f).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(height: u32, audio: Option<&str>) -> StreamFormat {
        StreamFormat {
            height: Some(height),
            video: format!("https://cdn.example/{height}.mp4"),
            audio: audio.map(|a| a.to_string()),
            headers: Vec::new(),
            ready_at: 0,
        }
    }

    fn sample() -> Job {
        Job {
            title: "A video".into(),
            formats: vec![format(1080, None), format(720, None), format(480, None)],
            is_live: false,
            source: String::new(),
        }
    }

    #[test]
    fn the_best_format_at_or_below_the_screen_is_chosen() {
        let job = sample();
        assert_eq!(choose(&job, Some(800)).unwrap().height, Some(720));
        assert_eq!(choose(&job, Some(2160)).unwrap().height, Some(1080));
        assert_eq!(choose(&job, Some(240)).unwrap().height, Some(1080), "falls back to the best");
    }

    #[test]
    fn a_muxed_format_wins_a_tie() {
        let mut job = sample();
        job.formats = vec![format(720, Some("https://a/audio")), format(720, None)];
        assert!(choose(&job, Some(720)).unwrap().audio.is_none());
    }

    #[test]
    fn jobs_are_opaque_and_bounded() {
        for i in 0..40 {
            let mut job = sample();
            job.title = format!("Video {i}");
            store(job);
        }
        assert!(jobs().lock().unwrap().len() <= 32);
    }
}
