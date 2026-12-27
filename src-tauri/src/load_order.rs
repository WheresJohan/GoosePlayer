use std::sync::{Mutex, atomic::{AtomicU64, Ordering::SeqCst}};

// Reserve immediately, even during a slow command. Only blocking workers
// acquire the commit lock, always before resume/disk locks, never across await.
pub static LOADS: LoadOrder = LoadOrder::new();

pub struct LoadOrder {
    latest: AtomicU64,
    pub(crate) gate: Mutex<crate::completion::Gate>,
    committed: Mutex<Commit>,
}

struct Commit {
    token: u64,
    stopped: bool,
}

#[derive(Debug, PartialEq)]
pub enum Checked<T> {
    Loaded(T),
    Refused { stopped: bool },
}

impl LoadOrder {
    pub(crate) const fn new() -> Self {
        Self { gate: Mutex::new(crate::completion::Gate::new()), latest: AtomicU64::new(0), committed: Mutex::new(Commit { token: 0, stopped: false }) }
    }

    pub fn note(&self) -> u64 {
        let _guard = self.gate.lock().unwrap_or_else(|p| p.into_inner());
        self.latest.fetch_add(1, SeqCst) + 1
    }

    pub fn current(&self, token: u64) -> bool {
        self.latest.load(SeqCst) == token
    }

    // A read must never change the committed load or its stopped state.
    pub fn inspect<T>(&self, token: u64, read: impl FnOnce() -> Option<T>) -> Option<T> {
        let state = self.committed.lock().unwrap_or_else(|p| p.into_inner());
        if state.stopped || state.token != token || !self.current(token) { return None; }
        let result = read();
        if self.current(token) { result } else { None }
    }

    // The caller must recheck current under gate before committing a decision.
    pub fn with_active(&self, token: u64, decide: impl FnOnce() -> bool) -> bool {
        let Ok(state) = self.committed.lock() else { return false; };
        !state.stopped && state.token == token && self.current(token) && decide()
    }

    pub fn commit<T>(&self, token: u64, action: impl FnOnce() -> T) -> Option<T> {
        let mut committed = self.committed.lock().unwrap_or_else(|p| p.into_inner());
        if !self.current(token) {
            return None;
        }
        *committed = Commit { token, stopped: false };
        Some(action())
    }

    // Check and clean up under the same lock. A delayed frontend close would
    // reserve a fresh token and could stop an unrelated replacement.
    pub fn commit_checked<T>(
        &self,
        token: u64,
        check: impl FnOnce() -> bool,
        load: impl FnOnce() -> T,
        stop: impl FnOnce() -> Result<(), String>,
    ) -> Option<Checked<T>> {
        let mut committed = self.committed.lock().unwrap_or_else(|p| p.into_inner());
        if !self.current(token) {
            return None;
        }
        let allowed = check();
        if !self.current(token) {
            return None;
        }
        if allowed {
            *committed = Commit { token, stopped: false };
            return Some(Checked::Loaded(load()));
        }
        let stopped = committed.stopped || stop().is_ok();
        *committed = Commit { token, stopped };
        Some(Checked::Refused { stopped })
    }

    pub fn home(&self, token: u64, close: impl FnOnce() -> Result<(), String>) -> Option<Result<(), String>> {
        // A newer reservation alone leaves the previous file active. Close
        // it unless a newer worker has already stopped or replaced it.
        let mut committed = self.committed.lock().unwrap_or_else(|p| p.into_inner());
        if committed.token > token {
            return None;
        }
        let result = close();
        *committed = Commit { token, stopped: result.is_ok() };
        Some(result)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reservation_invalidates_inflight_capture_and_inspection() {
        let loads = LoadOrder::new();
        let first = loads.note();
        let second = loads.commit(first, || loads.note()).unwrap();
        assert_eq!(loads.inspect(first, || Some(true)), None);
        assert_eq!(loads.commit(first, || panic!("stale")), None::<()>);
        loads.commit(second, || ());
        assert_eq!(loads.inspect(second, || { loads.note(); Some(true) }), None);
    }

    fn refuse(order: &LoadOrder, token: u64, stop: impl FnOnce() -> Result<(), String>) -> Option<Checked<()>> {
        order.commit_checked(token, || false, || panic!("unexpected load"), stop)
    }

    #[test]
    fn failed_home_retries_on_refusal() {
        let order = LoadOrder::new();
        order.commit(order.note(), || ());
        let home = order.note();
        let next = order.note();
        assert_eq!(order.home(home, || Err("stop".into())), Some(Err("stop".into())));
        verify_retry(&order, next);
    }

    #[test]
    fn failed_refusal_retries_on_next_refusal() {
        let order = LoadOrder::new();
        order.commit(order.note(), || ());
        let result = refuse(&order, order.note(), || Err("stop".into()));
        assert_eq!(result, Some(Checked::Refused { stopped: false }));
        verify_retry(&order, order.note());
    }

    fn verify_retry(order: &LoadOrder, next: u64) {
        let mut attempts = 0;
        let result = refuse(order, next, || { attempts += 1; Ok(()) });
        assert_eq!(attempts, 1);
        assert_eq!(result, Some(Checked::Refused { stopped: true }));
        assert_eq!(refuse(order, order.note(), || unreachable!()), result);
    }

    #[test]
    fn stale_retry_cannot_stop_newer_load() {
        let order = LoadOrder::new();
        order.commit(order.note(), || ());
        let home = order.note();
        assert_eq!(refuse(&order, order.note(), || Err("stop".into())), Some(Checked::Refused { stopped: false }));
        let retry = order.note();
        assert_eq!(order.commit(order.note(), || "new"), Some("new"));
        assert_eq!(refuse(&order, retry, || unreachable!()), None);
        assert!(order.home(home, || unreachable!()).is_none());
    }

    #[test]
    fn queued_home_and_refusal_stop_once_in_either_order() {
        for home_first in [false, true] {
            let order = LoadOrder::new();
            let mut stops = 0;
            let mut stop = || { stops += 1; Ok(()) };
            order.commit(order.note(), || ());
            let home = order.note();
            let load = order.note();
            if home_first { assert_eq!(order.home(home, &mut stop), Some(Ok(()))); }
            assert_eq!(refuse(&order, load, &mut stop), Some(Checked::Refused { stopped: true }));
            if !home_first { assert!(order.home(home, &mut stop).is_none()); }
            assert_eq!(stops, 1);
        }
    }

    #[test]
    fn successful_replacement_survives_queued_home() {
        let order = LoadOrder::new();
        order.commit(order.note(), || ());
        let home = order.note();
        let result = order.commit_checked(order.note(), || true, || "new", || unreachable!());
        assert_eq!(result, Some(Checked::Loaded("new")));
        assert!(order.home(home, || unreachable!()).is_none());
    }

    #[test]
    fn newer_reservation_during_check_cancels_refusal_cleanup() {
        let order = LoadOrder::new();
        let mut next = 0;
        let result = order.commit_checked(order.note(), || {
            next = order.note();
            false
        }, || (), || panic!("stale stop"));
        assert_eq!(result, None);
        assert_eq!(order.commit(next, || "new"), Some("new"));
    }

    #[test]
    fn late_stop_cannot_stop_new_local_file() {
        let order = LoadOrder::new();
        let page = order.note();
        let local = order.note();
        let mut playing = "old";
        order.commit(local, || playing = "local");
        order.commit(page, || playing = "stopped");
        assert_eq!(playing, "local");
    }

    #[test]
    fn home_after_ready_cancels_session_and_load() {
        let order = LoadOrder::new();
        let page = order.note();
        assert!(order.current(page));
        let mut events = vec![];
        order.home(order.note(), || { events.push("Home"); Ok(()) }).unwrap().unwrap();
        order.commit(page, || events.extend(["session", "loadfile"]));
        assert_eq!(events, ["Home"]);
    }

    #[test]
    fn normal_wait_stop_then_session_and_load() {
        let order = LoadOrder::new();
        let page = order.note();
        let mut events = vec![];
        order.commit(page, || events.push("stop"));
        order.commit(page, || events.extend(["session", "loadfile"]));
        assert_eq!(events, ["stop", "session", "loadfile"]);
    }

    #[test]
    fn queued_home_closes_previous_session_until_replaced() {
        let order = LoadOrder::new();
        let mut active = None;
        order.commit(order.note(), || active = Some("old"));
        let home = order.note();
        let page = order.note();
        order.home(home, || { active = None; Ok(()) });
        assert_eq!(active, None);
        order.commit(page, || active = Some("new"));
        assert_eq!(active, Some("new"));
    }

    #[test]
    fn queued_home_cannot_stop_committed_replacement() {
        let order = LoadOrder::new();
        let home = order.note();
        let mut active = None;
        order.commit(order.note(), || active = Some("local"));
        order.home(home, || { active = None; Ok(()) });
        assert_eq!(active, Some("local"));
    }
}
