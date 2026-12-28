//! When and how long a game was played, in words and as twelve bars.
use crate::library::Game;

#[derive(Default, Debug, PartialEq)]
pub struct Stats { /** what, and how much */ pub facts: Vec<(&'static str, String)>, pub title: String, /** which week or month, and the seconds played in it */ pub bars: Vec<(String, u64)> }

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
/// Year, month from 1, day, of a day counted from 1970.
pub fn date(day: i64) -> (i64, i64, i64) {
    let z = day + 719_468;
    let (era, e) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let y = (e - e / 1460 + e / 36_524 - e / 146_096) / 365;
    let d = e - (365 * y + y / 4 - y / 100);
    let m = (5 * d + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    (y + era * 400 + (month <= 2) as i64, month, d - (153 * m + 2) / 5 + 1)
}
/// And back.
pub fn day_of(y: i64, m: i64, d: i64) -> i64 {
    let y = y - (m <= 2) as i64;
    let (era, e) = (y.div_euclid(400), y.rem_euclid(400));
    era * 146_097 + e * 365 + e / 4 - e / 100 + (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1 - 719_468
}
pub fn long_date(day: i64) -> String { let (y, m, d) = date(day); format!("{d} {} {y}", MONTHS[m as usize - 1]) }
/// "5 h 35 min"
pub fn length(s: u64) -> String { let m = (s + 30) / 60; match (m / 60, m % 60) { (0, m) => format!("{} min", m.max(1)), (h, 0) => format!("{h} h"), (h, m) => format!("{h} h {m} min") } }

pub fn of(g: &Game, now: i64, day: impl Fn(i64) -> i64) -> Stats {
    let mut s = Stats::default();
    if g.played == 0 && g.seconds == 0 { return s }
    s.facts.push(("Played in total", length(g.seconds)));
    if g.played > 0 { s.facts.push(("Last played", long_date(day(g.played)))) }
    let n = g.plays.len() as u64;
    if n == 0 { return s }
    s.facts.push(("Times played", n.to_string()));
    s.facts.push(("Usually", length(g.plays.iter().map(|p| p.1).sum::<u64>() / n)));
    s.facts.push(("Longest", length(g.plays.iter().map(|p| p.1).max().unwrap_or(0))));
    // twelve weeks, or twelve months for what goes back further
    let week = |d: i64| (d + 3).div_euclid(7); // Monday is the first day
    let month = |d: i64| { let (y, m, _) = date(d); y * 12 + m - 1 };
    let (today, first) = (day(now), g.plays.iter().map(|p| day(p.0)).min().unwrap_or(0));
    let weeks = week(today) - week(first) < 12;
    let at = |d: i64| if weeks { week(d) } else { month(d) };
    s.bars = (0..12).map(|i| {
        let k = at(today) - 11 + i;
        let name = if weeks { let (_, m, d) = date(k * 7 - 3); format!("Week of {d} {}", MONTHS[m as usize - 1]) } else { format!("{} {}", MONTHS[k.rem_euclid(12) as usize], k.div_euclid(12)) };
        (name, g.plays.iter().filter(|p| at(day(p.0)) == k).map(|p| p.1).sum())
    }).collect();
    if s.bars.iter().all(|b| b.1 == 0) { s.bars.clear() }
    s.title = if weeks { "The last 12 weeks" } else { "The last 12 months" }.into();
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn days_and_dates() {
        for (d, want) in [(0, (1970, 1, 1)), (20816, (2026, 12, 29)), (11016, (2000, 2, 29)), (-1, (1969, 12, 31))] { assert_eq!(date(d), want); assert_eq!(day_of(want.0, want.1, want.2), d) }
        assert_eq!([20, 3600, 20100].map(length), ["1 min", "1 h", "5 h 35 min"]);
    }
    #[test]
    fn counts_weeks_and_months() {
        let (day, now) = (|t: i64| t / 86400, 20816 * 86400 + 50000); // Tuesday, 29 December 2026
        let at = |days: i64, s: u64| (now - days * 86400, s);
        let mut g = Game { seconds: 9000, played: at(1, 0).0, plays: vec![at(1, 3600), at(2, 1800), at(1, 600)], ..Default::default() };
        let s = of(&g, now, day);
        assert_eq!(s.facts[1..], [("Last played", "28 December 2026".to_string()), ("Times played", "3".into()), ("Usually", "33 min".into()), ("Longest", "1 h".into())]);
        assert_eq!((s.bars[11].clone(), s.bars[10].clone()), (("Week of 28 December".into(), 4200), ("Week of 21 December".into(), 1800)));
        g.plays.push(at(120, 7200)); // 31 August
        let s = of(&g, now, day);
        assert_eq!((s.title.as_str(), s.bars[7].clone(), s.bars[11].1), ("The last 12 months", ("August 2026".into(), 7200), 6000));
        assert_eq!(of(&Game::default(), now, day), Stats::default());
        assert!(of(&Game { seconds: 60, ..Default::default() }, now, day).bars.is_empty());
    }
}
