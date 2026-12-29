//! What is being downloaded or worked on right now, for the small card at the top right. It belongs to no menu, so it stays when one closes.
use std::{sync::{Mutex, atomic::{AtomicU64, Ordering::Relaxed}}, time::{Duration, Instant}};

struct One { id: u64, name: String, line: String, part: f32, began: Instant, /** what is being fetched, before the amount */ what: String, /** when the first bytes were heard of, and how many */ from: Option<(Instant, u64)> }
static ALL: Mutex<Vec<One>> = Mutex::new(vec![]);
static NEXT: AtomicU64 = AtomicU64::new(1);
static TOLD: Mutex<Option<Instant>> = Mutex::new(None);
/// What is over before this is not worth a card.
const SHORT: Duration = Duration::from_millis(400);

/// One piece of work. The card goes when this is dropped, however the work ended.
pub struct Job { id: u64, steps: u64, done: AtomicU64, unit: &'static str }
impl Job {
    pub fn new(name: &str) -> Self { Self::steps(name, 0, "") }
    /// `n` pieces, each reported with `step`: "3 of 38 games".
    pub fn steps(name: &str, n: usize, unit: &'static str) -> Self {
        let id = NEXT.fetch_add(1, Relaxed);
        if let Ok(mut a) = ALL.lock() { a.push(One { id, name: name.into(), line: if n > 0 { format!("0 of {n} {unit}") } else { "Starting".into() }, part: if n > 0 { 0. } else { -1. }, began: Instant::now(), what: String::new(), from: None }) }
        std::thread::spawn(|| { std::thread::sleep(SHORT); tell(true) });
        Self { id, steps: n as u64, done: AtomicU64::new(0), unit }
    }
    fn change(&self, f: impl FnOnce(&mut One)) { if let Ok(mut a) = ALL.lock() && let Some(o) = a.iter_mut().find(|o| o.id == self.id) { f(o) } tell(false) }
    pub fn step(&self) {
        let n = self.done.fetch_add(1, Relaxed) + 1;
        self.change(|o| (o.line, o.part) = (format!("{n} of {} {}", self.steps, self.unit), n as f32 / self.steps.max(1) as f32));
    }
    /// Another part of the same work begins; how much there is to do is not known yet.
    pub fn now(&self, line: &str) { self.change(|o| (o.line, o.part, o.what, o.from) = (line.into(), -1., String::new(), None)) }
    /// The work goes on to one thing of its game: "Trailer: looking on Steam", and later "Trailer: 4 of 90 MB, 3.1 MB/s".
    pub fn of(&self, what: &str, doing: &str) { self.change(|o| (o.line, o.part, o.what, o.from) = (format!("{what}: {doing}"), -1., what.into(), None)) }
    /// `about`: the total is an estimate. 0: nobody knows it.
    pub fn bytes(&self, done: u64, total: u64, about: bool) {
        self.change(|o| {
            let (since, had) = *o.from.get_or_insert((Instant::now(), done));
            let secs = since.elapsed().as_secs_f64();
            o.line = amount(done, total, about);
            if secs >= 1. && done > had { o.line += &format!(", {:.1} MB/s", (done - had) as f64 / secs / 1048576.) }
            if !o.what.is_empty() { o.line = format!("{}: {}", o.what, o.line) }
            o.part = if total > 0 { (done as f32 / total as f32).min(1.) } else { -1. };
        })
    }
}
impl Drop for Job { fn drop(&mut self) { if let Ok(mut a) = ALL.lock() { a.retain(|o| o.id != self.id) } tell(true) } }

fn amount(done: u64, total: u64, about: bool) -> String {
    let mb = |n: u64| { let v = n as f64 / 1048576.; if total.max(done) >= 100 << 20 { format!("{v:.0}") } else { format!("{v:.1}") } };
    if total == 0 { format!("{} MB", mb(done)) } else { format!("{} of {}{} MB", mb(done), if about { "about " } else { "" }, mb(total.max(done))) }
}
/// Many threads report many times a second: the window hears of it ten times.
fn tell(now: bool) {
    let Ok(mut t) = TOLD.lock() else { return };
    if !now && t.is_some_and(|t| t.elapsed() < Duration::from_millis(100)) { return }
    *t = Some(Instant::now());
    drop(t);
    crate::app::show_progress();
}
/// The cards to show: name, how much of how much, and the part that is done, or -1. At most three, the rest is counted.
pub fn cards() -> Vec<(String, String, f32)> {
    let Ok(a) = ALL.lock() else { return vec![] };
    let long: Vec<&One> = a.iter().filter(|o| o.began.elapsed() >= SHORT).collect();
    let mut v: Vec<_> = long.iter().take(3).map(|o| (o.name.clone(), o.line.clone(), o.part)).collect();
    if long.len() > 3 { v.push((format!("And {} more", long.len() - 3), String::new(), -2.)) }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn says_how_much_of_how_much() {
        assert_eq!(amount(44040192, 123731968, true), "42 of about 118 MB");
        assert_eq!((amount(1572864, 18874368, false), amount(1572864, 0, false)), ("1.5 of 18.0 MB".into(), "1.5 MB".into()));
        let j = Job::steps("Pictures", 38, "games");
        j.step(); j.step();
        assert!(!cards().iter().any(|c| c.0 == "Pictures"), "short work shows nothing");
        std::thread::sleep(SHORT);
        assert!(cards().contains(&("Pictures".into(), "2 of 38 games".into(), 2. / 38.)));
        drop(j);
        assert!(!cards().iter().any(|c| c.0 == "Pictures"));
    }
}
