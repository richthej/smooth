//! What is known about the programs on this computer, and the orders to list them in.
use crate::date::Date;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    #[default]
    Name,
    Size,
    Used,
    Since,
}
impl Order {
    pub const ALL: [Order; 4] = [Order::Name, Order::Size, Order::Used, Order::Since];
}

/// What is not known is `None` or empty. Times are local, in seconds since 1970.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub publisher: String,
    pub version: String,
    /// Bytes on the disk.
    pub size: Option<u64>,
    /// When it was started or used last.
    pub used: Option<i64>,
    /// When it was installed.
    pub since: Option<i64>,
}

/// How large a folder was found to be, and when.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Weight {
    pub bytes: u64,
    pub version: String,
    pub day: i64,
}
/// By folder.
pub type Weights = std::collections::BTreeMap<String, Weight>;
impl Weight {
    /// Whether it is time to look again.
    pub fn old(&self, version: &str, today: i64) -> bool {
        self.version != version || !(0..14).contains(&(today - self.day))
    }
}

/// Which place each of them gets. They come sorted by name, and that stays the order among equals.
/// The largest and the latest are first; what is not known is last, whichever way round.
pub fn sorted(v: &[&Facts], order: Order, back: bool) -> Vec<usize> {
    let mut at: Vec<usize> = (0..v.len()).collect();
    let by = |i: usize| match order {
        Order::Name => Some(0),
        Order::Size => v[i].size.map(|n| n as i64),
        Order::Used => v[i].used,
        Order::Since => v[i].since,
    };
    match (order, back) {
        (Order::Name, false) => {}
        (Order::Name, true) => at.reverse(),
        (_, false) => at.sort_by_key(|i| (by(*i).is_none(), Reverse(by(*i)))),
        (_, true) => at.sort_by_key(|i| (by(*i).is_none(), by(*i))),
    }
    at
}

/// `20251224`, as installers write it.
pub fn day(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.len() != 8 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let d = Date::parse(&format!("{}-{}-{}", &s[..4], &s[4..6], &s[6..]))?;
    (d.y > 1990).then(|| d.at(0))
}

/// Windows counts how often programs are started. The names are written in this simple cipher.
pub fn rot13(s: &str) -> String {
    let turn = |c: char, a: u8| ((c as u8 - a + 13) % 26 + a) as char;
    s.chars()
        .map(|c| match c {
            'a'..='z' => turn(c, b'a'),
            'A'..='Z' => turn(c, b'A'),
            c => c,
        })
        .collect()
}
/// When a program was started last, from what is counted about it: seconds since 1970, UTC.
pub fn started(data: &[u8]) -> Option<i64> {
    let t = u64::from_le_bytes(data.get(60..68)?.try_into().ok()?);
    // 100 ns since 1601.
    let secs = (t / 10_000_000) as i64 - 11_644_473_600;
    (secs > 0).then_some(secs)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn largest_and_latest_first_and_the_unknown_last() {
        let f = |size, used| Facts { size, used, ..Default::default() };
        let v = [f(Some(5), None), f(None, Some(9)), f(Some(70), Some(3)), f(Some(5), Some(9)), f(Some(0), None)];
        let v: Vec<&Facts> = v.iter().collect();
        assert_eq!(sorted(&v, Order::Name, false), [0, 1, 2, 3, 4]);
        assert_eq!(sorted(&v, Order::Name, true), [4, 3, 2, 1, 0]);
        assert_eq!(sorted(&v, Order::Size, false), [2, 0, 3, 4, 1]);
        assert_eq!(sorted(&v, Order::Size, true), [4, 0, 3, 2, 1]);
        assert_eq!(sorted(&v, Order::Used, false), [1, 3, 2, 0, 4]);
        assert_eq!(sorted(&v, Order::Used, true), [2, 1, 3, 0, 4]);
        assert_eq!(sorted(&v, Order::Since, true), [0, 1, 2, 3, 4]);
    }
    #[test]
    fn a_size_is_kept_for_a_while() {
        let w = Weight { bytes: 1, version: "2.0".into(), day: 100 };
        assert!(!w.old("2.0", 100) && !w.old("2.0", 113));
        assert!(w.old("2.1", 100) && w.old("2.0", 114) && w.old("2.0", 99));
    }
    #[test]
    fn days_of_installers() {
        assert_eq!(day("20251224"), Some(Date::new(2025, 12, 24).at(0)));
        for bad in ["", "2025", "24.12.2025", "20251341", "00000000", "２０２５"] {
            assert_eq!(day(bad), None, "{bad}");
        }
    }
    #[test]
    fn what_windows_counts() {
        assert_eq!(rot13("Zvpebfbsg.Jvaqbjf.Rkcybere"), "Microsoft.Windows.Explorer");
        assert_eq!(rot13(r"{6Q809377-6NS0}\ż-1"), r"{6D809377-6AF0}\ż-1");
        let mut d = vec![0u8; 72];
        assert_eq!(started(&d), None);
        // 1 January 2026.
        d[60..68].copy_from_slice(&((1_767_225_600u64 + 11_644_473_600) * 10_000_000).to_le_bytes());
        assert_eq!(started(&d), Some(1_767_225_600));
        assert_eq!(started(&d[..40]), None);
    }
}
