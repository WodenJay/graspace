//! Reads the login environment while the daemon already serves windows.
use gsp_agents::environment::Variables;
use std::{
    env,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

/// Gives up early once the flag is set.
type Read = fn(&AtomicBool) -> Option<Variables>;

pub struct Late {
    read: Read,
    missing: bool,
    offered: Option<Variables>,
    attempt: Option<Attempt>,
}

struct Attempt {
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<Option<Variables>>>,
}

impl Attempt {
    fn start(read: Read) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        Self {
            cancel,
            thread: Some(thread::spawn(move || read(&flag))),
        }
    }

    fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    fn result(mut self) -> Option<Variables> {
        self.thread.take()?.join().ok()?
    }
}

impl Drop for Attempt {
    /// Waits, so that a hanging profile never outlives the daemon.
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Late {
    pub fn new(missing: bool, read: Read) -> Self {
        Self {
            read,
            missing,
            offered: None,
            attempt: missing.then(|| Attempt::start(read)),
        }
    }

    /// A window opened. It may have read the environment itself.
    pub fn ask(&mut self, offered: Option<Variables>) {
        if !self.missing {
            return;
        }
        if offered.is_some() {
            self.offered = offered;
        } else if self.attempt.is_none() {
            self.attempt = Some(Attempt::start(self.read));
        }
    }

    pub fn loading(&self) -> bool {
        self.attempt.is_some()
    }

    pub fn missing(&self) -> bool {
        self.missing
    }

    /// What the process's own environment lacks, once.
    pub fn poll(&mut self) -> Option<Variables> {
        let read = self
            .attempt
            .take_if(|attempt| attempt.finished())
            .and_then(Attempt::result);
        let mut found = self.offered.take().or(read)?;
        self.missing = false;
        self.attempt = None;
        found
            .retain(|(key, value)| super::applies(key) && env::var_os(key).as_ref() != Some(value));
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn exports(value: &str) -> Variables {
        vec![("GRASPACE_TEST".into(), value.into())]
    }

    fn settle(late: &mut Late) -> Option<Variables> {
        loop {
            let found = late.poll();
            if found.is_some() || !late.loading() {
                return found;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_window_retries_a_failed_attempt() {
        static WORKS: AtomicBool = AtomicBool::new(false);
        let mut late = Late::new(true, |_| {
            WORKS.load(Ordering::Relaxed).then(|| exports("read"))
        });
        assert_eq!(settle(&mut late), None);
        assert!(late.missing());
        WORKS.store(true, Ordering::Relaxed);
        assert_eq!(settle(&mut late), None);
        late.ask(None);
        assert_eq!(settle(&mut late), Some(exports("read")));
        assert!(!late.missing());
    }

    #[test]
    fn the_first_environment_stays_and_ends_a_hanging_attempt() {
        let hang: Read = |cancel| {
            while !cancel.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(1));
            }
            None
        };
        let mut late = Late::new(true, hang);
        assert_eq!(late.poll(), None);
        late.ask(Some(exports("first")));
        assert_eq!(late.poll(), Some(exports("first")));
        assert!(!late.loading());
        late.ask(Some(exports("second")));
        late.ask(None);
        assert!(!late.loading());
        assert_eq!(late.poll(), None);
    }

    #[test]
    fn a_complete_startup_reads_nothing_again() {
        let mut late = Late::new(false, |_| Some(exports("read")));
        late.ask(None);
        late.ask(Some(exports("offered")));
        assert!(!late.loading());
        assert_eq!(late.poll(), None);
    }
}
