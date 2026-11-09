//! The stretches two texts differ in, by Myers' O(ND) difference algorithm
//! with its linear-space middle snake — as Google's diff-match-patch
//! (`diff_main`, `diff_bisect`) does it, without its timeout or speed-ups.
//!
//! Compared by `char`, so no stretch ever starts or ends inside a surrogate
//! pair once its ends are turned into UTF-16 offsets.

use std::ops::Range;

/// A stretch of `old` replaced by one of `new`; either may be empty, not both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Change {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

/// The changes that turn `old` into `new`, in order and apart: between any
/// two of them, and around them, the texts are equal and as long as Myers'
/// shortest edit script makes them.
pub(crate) fn changes(old: &[char], new: &[char]) -> Vec<Change> {
    let mut out: Vec<Change> = Vec::new();
    diff(old, new, 0, 0, &mut out);
    // A split can fall inside one replacement; its halves are one change.
    let mut merged: Vec<Change> = Vec::with_capacity(out.len());
    for change in out {
        match merged.last_mut() {
            Some(last) if last.old.end == change.old.start && last.new.end == change.new.start => {
                last.old.end = change.old.end;
                last.new.end = change.new.end;
            }
            _ => merged.push(change),
        }
    }
    merged
}

fn diff(old: &[char], new: &[char], old_at: usize, new_at: usize, out: &mut Vec<Change>) {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[prefix..], &new[prefix..]);
    let (old_at, new_at) = (old_at + prefix, new_at + prefix);
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (old, new) = (&old[..old.len() - suffix], &new[..new.len() - suffix]);
    if old.is_empty() && new.is_empty() {
        return;
    }
    let whole = Change {
        old: old_at..old_at + old.len(),
        new: new_at..new_at + new.len(),
    };
    if old.is_empty() || new.is_empty() {
        out.push(whole);
        return;
    }
    // The shorter text found whole in the longer is all they share; one
    // character not found there shares nothing (diff-match-patch's
    // `diff_compute`, which never bisects a single character).
    let (short, long) = if old.len() < new.len() {
        (old, new)
    } else {
        (new, old)
    };
    if let Some(at) = long.windows(short.len()).position(|run| run == short) {
        let end = at + short.len();
        if old.len() < new.len() {
            out.push(Change {
                old: old_at..old_at,
                new: new_at..new_at + at,
            });
            out.push(Change {
                old: old_at + old.len()..old_at + old.len(),
                new: new_at + end..new_at + new.len(),
            });
        } else {
            out.push(Change {
                old: old_at..old_at + at,
                new: new_at..new_at,
            });
            out.push(Change {
                old: old_at + end..old_at + old.len(),
                new: new_at + new.len()..new_at + new.len(),
            });
        }
        return;
    }
    if short.len() == 1 {
        out.push(whole);
        return;
    }
    match middle_snake(old, new) {
        Some((x, y)) => {
            diff(&old[..x], &new[..y], old_at, new_at, out);
            diff(&old[x..], &new[y..], old_at + x, new_at + y, out);
        }
        None => out.push(whole),
    }
}

/// Where the shortest edit script's forward and reverse paths meet: a point
/// splitting the problem in two smaller ones. `old` and `new` are non-empty
/// and differ in their first and last characters.
fn middle_snake(old: &[char], new: &[char]) -> Option<(usize, usize)> {
    let (n, m) = (old.len() as isize, new.len() as isize);
    let max_d = (n + m + 1) / 2;
    let offset = max_d;
    let length = 2 * max_d;
    let mut forward = vec![-1isize; length as usize];
    let mut reverse = vec![-1isize; length as usize];
    forward[(offset + 1) as usize] = 0;
    reverse[(offset + 1) as usize] = 0;
    let delta = n - m;
    // With an odd delta the paths meet on a forward step, else a reverse one.
    let front = delta % 2 != 0;
    let (mut k1_start, mut k1_end, mut k2_start, mut k2_end) = (0isize, 0isize, 0isize, 0isize);
    for d in 0..max_d {
        let mut k1 = -d + k1_start;
        while k1 <= d - k1_end {
            let k1_offset = (offset + k1) as usize;
            let mut x1 = if k1 == -d || (k1 != d && forward[k1_offset - 1] < forward[k1_offset + 1])
            {
                forward[k1_offset + 1]
            } else {
                forward[k1_offset - 1] + 1
            };
            let mut y1 = x1 - k1;
            while x1 < n && y1 < m && old[x1 as usize] == new[y1 as usize] {
                x1 += 1;
                y1 += 1;
            }
            forward[k1_offset] = x1;
            if x1 > n {
                k1_end += 2;
            } else if y1 > m {
                k1_start += 2;
            } else if front {
                let k2_offset = offset + delta - k1;
                if (0..length).contains(&k2_offset) && reverse[k2_offset as usize] != -1 {
                    let x2 = n - reverse[k2_offset as usize];
                    if x1 >= x2 {
                        return Some((x1 as usize, y1 as usize));
                    }
                }
            }
            k1 += 2;
        }
        let mut k2 = -d + k2_start;
        while k2 <= d - k2_end {
            let k2_offset = (offset + k2) as usize;
            let mut x2 = if k2 == -d || (k2 != d && reverse[k2_offset - 1] < reverse[k2_offset + 1])
            {
                reverse[k2_offset + 1]
            } else {
                reverse[k2_offset - 1] + 1
            };
            let mut y2 = x2 - k2;
            while x2 < n && y2 < m && old[(n - x2 - 1) as usize] == new[(m - y2 - 1) as usize] {
                x2 += 1;
                y2 += 1;
            }
            reverse[k2_offset] = x2;
            if x2 > n {
                k2_end += 2;
            } else if y2 > m {
                k2_start += 2;
            } else if !front {
                let k1_offset = offset + delta - k2;
                if (0..length).contains(&k1_offset) && forward[k1_offset as usize] != -1 {
                    let x1 = forward[k1_offset as usize];
                    let y1 = offset + x1 - k1_offset;
                    if x1 >= n - x2 {
                        return Some((x1 as usize, y1 as usize));
                    }
                }
            }
            k2 += 2;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(text: &str) -> Vec<char> {
        text.chars().collect()
    }

    /// Applying the changes to `old` gives `new`, and what lies between
    /// them is equal in both.
    fn check(old: &str, new: &str) -> Vec<Change> {
        let (a, b) = (chars(old), chars(new));
        let changes = changes(&a, &b);
        let mut rebuilt = Vec::new();
        let (mut at_old, mut at_new) = (0, 0);
        for change in &changes {
            assert!(
                !change.old.is_empty() || !change.new.is_empty(),
                "{changes:?}"
            );
            assert!(change.old.start >= at_old && change.new.start >= at_new);
            assert_eq!(
                a[at_old..change.old.start],
                b[at_new..change.new.start],
                "{old:?} → {new:?}: {changes:?}"
            );
            rebuilt.extend_from_slice(&a[at_old..change.old.start]);
            rebuilt.extend_from_slice(&b[change.new.clone()]);
            at_old = change.old.end;
            at_new = change.new.end;
        }
        assert_eq!(a[at_old..], b[at_new..], "{old:?} → {new:?}: {changes:?}");
        rebuilt.extend_from_slice(&a[at_old..]);
        assert_eq!(rebuilt, b, "{old:?} → {new:?}: {changes:?}");
        changes
    }

    #[test]
    fn separate_changes_stay_separate() {
        let changes = check(
            "Call __init__ first, then run.",
            "Invoke __init__ first, then execute.",
        );
        assert_eq!(
            changes[0],
            Change {
                old: 0..4,
                new: 0..6
            }
        );
        // Myers keeps the "u" of "run" equal inside "execute", so that word
        // may be two changes; every one of them lies within it, and the text
        // between the two words is never part of a change.
        assert!(changes.len() >= 2, "{changes:?}");
        assert!(
            changes[1..]
                .iter()
                .all(|change| change.old.start >= 26 && change.old.end <= 29),
            "{changes:?}"
        );
    }

    #[test]
    fn insertions_deletions_and_nothing() {
        assert!(check("same", "same").is_empty());
        assert_eq!(
            check("", "new"),
            vec![Change {
                old: 0..0,
                new: 0..3
            }]
        );
        assert_eq!(
            check("old", ""),
            vec![Change {
                old: 0..3,
                new: 0..0
            }]
        );
        assert_eq!(
            check("hello world", "hello, world"),
            vec![Change {
                old: 5..5,
                new: 5..6
            }]
        );
        assert_eq!(
            check("abc", "xyz"),
            vec![Change {
                old: 0..3,
                new: 0..3
            }]
        );
    }

    /// Characters, not UTF-16 units: two emoji sharing a high surrogate are
    /// still two different characters.
    #[test]
    fn pairs_are_compared_whole() {
        assert_eq!(
            check("😀😀", "😀😁"),
            vec![Change {
                old: 1..2,
                new: 1..2
            }]
        );
    }

    /// A deterministic spread of edits, each checked to rebuild exactly.
    #[test]
    fn every_script_rebuilds_the_new_text() {
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let alphabet = ['a', 'b', 'c', ' ', '_', '*', '😀', 'é'];
        for _ in 0..500 {
            let len = (next() % 24) as usize;
            let old: String = (0..len)
                .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
                .collect();
            let mut new: Vec<char> = old.chars().collect();
            for _ in 0..(next() % 5) {
                let at = (next() % (new.len() as u64 + 1)) as usize;
                match next() % 3 {
                    0 if at < new.len() => {
                        new.remove(at);
                    }
                    1 if at < new.len() => {
                        new[at] = alphabet[(next() % alphabet.len() as u64) as usize];
                    }
                    _ => new.insert(at, alphabet[(next() % alphabet.len() as u64) as usize]),
                }
            }
            let new: String = new.into_iter().collect();
            check(&old, &new);
        }
    }
}
