//! Which desktop picture belongs to which time. A scene lasts from its start until another begins,
//! so there are no gaps to fill and no overlaps to settle.
use crate::date::Date;
use serde::{Deserialize, Serialize};

const DAY: i64 = 1440;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Source {
    /// Every picture in the library.
    All,
    Starred,
    Folder(String),
    Picture(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scene {
    pub name: String,
    /// Minutes after midnight.
    pub start: u16,
    /// From Monday to Sunday.
    pub days: [bool; 7],
    pub source: Source,
    /// Another picture every so many minutes; 0: the same one for as long as the scene lasts.
    pub every: u32,
    pub shuffle: bool,
    /// A picture of its own for each screen.
    pub each: bool,
    /// How often "next" was pressed.
    pub skip: u32,
}
impl Default for Scene {
    fn default() -> Self {
        Scene { name: String::new(), start: 480, days: [true; 7], source: Source::All, every: 60, shuffle: true, each: false, skip: 0 }
    }
}

/// The scene of a moment (local seconds) and when it began.
pub fn active(scenes: &[Scene], now: i64) -> Option<(usize, i64)> {
    let (today, minute) = (Date::of(now), now.rem_euclid(86_400) / 60);
    (0..=7).find_map(|back| {
        let day = today.add(-back);
        scenes
            .iter()
            .enumerate()
            .filter(|(_, s)| s.days[day.weekday()] && (back > 0 || s.start as i64 <= minute))
            // Of two that start together the later one in the list counts.
            .max_by_key(|(i, s)| (s.start, *i))
            .map(|(i, s)| (i, day.at(s.start as i64)))
    })
}
/// How many times the picture has changed since the scene began.
pub fn step(s: &Scene, began: i64, now: i64) -> i64 {
    if s.every == 0 {
        0
    } else {
        (now - began).max(0) / (s.every as i64 * 60)
    }
}
/// Seconds until something changes. `None`: never.
pub fn wait(scenes: &[Scene], now: i64) -> Option<i64> {
    let (i, began) = active(scenes, now)?;
    let s = &scenes[i];
    let turn = (s.every > 0).then(|| began + (step(s, began, now) + 1) * s.every as i64 * 60);
    let next = (0..=7).find_map(|ahead| {
        let day = Date::of(now).add(ahead);
        scenes.iter().filter(|s| s.days[day.weekday()]).map(|s| day.at(s.start as i64)).filter(|t| *t > now).min()
    });
    [turn, next].into_iter().flatten().min().map(|t| t - now)
}

/// Which of `n` pictures comes at a step. Shuffled, every picture comes once before any comes
/// again, and the order needs no memory: it follows from the seed.
pub fn pick(n: usize, step: u64, seed: u64, shuffle: bool) -> usize {
    if n < 2 {
        return 0;
    }
    let (round, at) = (step / n as u64, (step % n as u64) as usize);
    if !shuffle {
        return at;
    }
    let order = |round: u64| {
        let mut v: Vec<usize> = (0..n).collect();
        let mut x = seed ^ round.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        for i in (1..n).rev() {
            // xorshift64*
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            v.swap(i, (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % (i + 1));
        }
        v
    };
    let mut now = order(round);
    // Not the same picture at the end of one round and the start of the next.
    if round > 0 && order(round - 1).last() == now.first() {
        now.swap(0, n - 1);
    }
    now[at]
}
/// A number that differs from scene to scene and from day to day.
pub fn seed(s: &Scene, began: i64) -> u64 {
    s.name.bytes().chain(s.start.to_le_bytes()).fold(0xcbf2_9ce4_8422_2325 ^ (began / 86_400) as u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}
/// The day as stretches of (start, end, scene), for drawing it.
pub fn day(scenes: &[Scene], d: Date) -> Vec<(u16, u16, usize)> {
    let mut starts: Vec<u16> = scenes.iter().filter(|s| s.days[d.weekday()]).map(|s| s.start).collect();
    starts.push(0);
    starts.sort_unstable();
    starts.dedup();
    let ends = starts.iter().skip(1).copied().chain([DAY as u16]);
    starts.iter().zip(ends).filter_map(|(a, b)| active(scenes, d.at(*a as i64)).map(|(i, _)| (*a, b, i))).collect()
}

/// `8:30`, `830`, `8`, `8pm`, `20.30` as minutes after midnight.
pub fn time(text: &str) -> Option<u16> {
    let t = text.trim().to_lowercase().replace(' ', "");
    let (t, half) = match t.strip_suffix("pm").or(t.strip_suffix('p')) {
        Some(r) => (r.to_string(), Some(true)),
        None => match t.strip_suffix("am").or(t.strip_suffix('a')) {
            Some(r) => (r.to_string(), Some(false)),
            None => (t, None),
        },
    };
    let (h, m) = match t.split_once([':', '.']) {
        Some((h, m)) if m.len() == 2 => (h.parse::<u16>().ok()?, m.parse::<u16>().ok()?),
        Some(_) => return None,
        None if t.len() > 2 && t.len() < 5 && t.is_ascii() => (t[..t.len() - 2].parse().ok()?, t[t.len() - 2..].parse().ok()?),
        None => (t.parse().ok()?, 0),
    };
    let h = match half {
        Some(_) if !(1..=12).contains(&h) => return None,
        Some(pm) => h % 12 + if pm { 12 } else { 0 },
        None => h,
    };
    (h < 24 && m < 60).then(|| h * 60 + m)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scene(name: &str, start: u16, days: [bool; 7], every: u32) -> Scene {
        Scene { name: name.into(), start, days, every, ..Default::default() }
    }
    const ALL: [bool; 7] = [true; 7];
    const WEEK: [bool; 7] = [true, true, true, true, true, false, false];
    #[test]
    fn a_scene_lasts_until_the_next() {
        let s = [scene("day", 480, ALL, 0), scene("night", 1200, ALL, 0)];
        let d = Date::new(2026, 12, 23); // Wednesday
        let at = |m: i64| active(&s, d.at(m)).unwrap();
        assert_eq!(at(480), (0, d.at(480)));
        assert_eq!(at(1199).0, 0);
        assert_eq!(at(1200).0, 1);
        assert_eq!(at(10), (1, d.add(-1).at(1200)), "last night goes on after midnight");
        assert_eq!(active(&[], d.at(5)), None);
        assert_eq!(active(&[scene("never", 0, [false; 7], 0)], d.at(5)), None);
    }
    #[test]
    fn weekdays_only() {
        let s = [scene("work", 540, WEEK, 0)];
        let sunday = Date::new(2026, 12, 27);
        assert_eq!(active(&s, sunday.at(600)), Some((0, sunday.add(-2).at(540))));
        assert_eq!(wait(&s, sunday.at(600)), Some((1440 - 600 + 540) * 60));
    }
    #[test]
    fn waits_for_whatever_comes_first() {
        let s = [scene("day", 480, ALL, 60), scene("night", 1200, ALL, 0)];
        let d = Date::new(2026, 12, 23);
        assert_eq!(wait(&s, d.at(490)), Some(50 * 60));
        assert_eq!(wait(&s, d.at(1190)), Some(10 * 60));
        assert_eq!(wait(&s, d.at(1200)), Some((1440 - 1200 + 480) * 60));
        assert_eq!(step(&s[0], d.at(480), d.at(605)), 2);
        assert_eq!(wait(&[], d.at(5)), None);
        assert!(wait(&s, d.at(480)).unwrap() > 0, "never at once again");
    }
    #[test]
    fn shuffled_pictures_come_once_each() {
        for n in [1usize, 2, 3, 10, 57] {
            let mut last = None;
            for round in 0..4u64 {
                let mut v: Vec<usize> = (0..n as u64).map(|i| pick(n, round * n as u64 + i, 7, true)).collect();
                if n > 2 {
                    assert_ne!(last, v.first().copied());
                }
                last = v.last().copied();
                v.sort_unstable();
                assert_eq!(v, (0..n).collect::<Vec<_>>());
            }
        }
        assert_eq!((0..5).map(|i| pick(3, i, 7, false)).collect::<Vec<_>>(), [0, 1, 2, 0, 1]);
        assert_eq!(pick(0, 5, 7, true), 0);
    }
    #[test]
    fn a_day_in_stretches() {
        let s = [scene("day", 480, ALL, 0), scene("night", 1200, WEEK, 0)];
        let wed = Date::new(2026, 12, 23);
        assert_eq!(day(&s, wed), [(0, 480, 1), (480, 1200, 0), (1200, 1440, 1)]);
        assert_eq!(day(&s, wed.add(4)), [(0, 480, 0), (480, 1440, 0)]);
        assert_eq!(day(&[], wed), []);
    }
    #[test]
    fn times_as_people_type_them() {
        for (t, m) in [("8", 480), ("8:30", 510), ("0830", 510), ("830", 510), ("8pm", 1200), ("12am", 0), ("12 pm", 720), ("20.30", 1230), ("8:30 PM", 1230)] {
            assert_eq!(time(t), Some(m), "{t}");
        }
        for t in ["", "25", "8:3", "8:60", "13pm", "x", "0am", "12345", "8:"] {
            assert_eq!(time(t), None, "{t}");
        }
    }
    #[test]
    fn scenes_survive_a_file() {
        let s = scene("day", 480, WEEK, 15);
        assert_eq!(serde_json::from_str::<Scene>(&serde_json::to_string(&s).unwrap()).unwrap(), s);
        assert_eq!(serde_json::from_str::<Scene>(r#"{"name":"x"}"#).unwrap().start, 480);
    }
}
