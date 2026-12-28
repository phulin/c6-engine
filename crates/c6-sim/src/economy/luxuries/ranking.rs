//! Resource allocation uses the XP2 ASL sort for both lists. Small ties
//! retain the previous distribution order. Large ties cluster at the median.
use std::cmp::{Ordering, Reverse};

pub(in crate::economy) fn rank<T, K: Ord>(rows: &mut [T], key: impl Fn(&T) -> K + Copy) {
    let mut pending = Vec::new();
    let mut remaining = rows;
    let mut budget = remaining.len();
    loop {
        if remaining.len() <= 32 {
            remaining.sort_by_key(key);
        } else if budget == 0 {
            crate::progression::ranking::heap_sort(remaining, |r| Reverse(key(r)));
        } else {
            let (lo, hi) = cluster(remaining, key);
            budget = budget / 2 + budget / 4;
            let (left, right) = remaining.split_at_mut(hi);
            pending.push((right, budget));
            remaining = &mut left[..lo];
            continue;
        }
        let Some(next) = pending.pop() else { break };
        (remaining, budget) = next;
    }
}

fn cluster<T, K: Ord>(rows: &mut [T], key: impl Fn(&T) -> K) -> (usize, usize) {
    let end = rows.len() - 1;
    let mid = rows.len() / 2;
    let mut median = |a: usize, b: usize, c: usize| {
        for (i, j) in [(a, b), (b, c), (a, b)] {
            if key(&rows[i]) > key(&rows[j]) {
                rows.swap(i, j);
            }
        }
    };
    if end > 40 {
        let step = (end + 1) / 8;
        for i in [step, mid, end - step] {
            median(i - step, i, i + step);
        }
        median(step, mid, end - step);
    } else {
        median(0, mid, end);
    }
    let pivot = key(&rows[mid]);
    let (mut start, mut stop) = (mid, mid + 1);
    let (mut left, mut right) = (start, stop);
    loop {
        // Grow a central band of equals, scanning outside it for inversions.
        while right <= end {
            match key(&rows[right]).cmp(&pivot) {
                Ordering::Less => break,
                Ordering::Equal => {
                    rows.swap(right, stop);
                    stop += 1;
                }
                Ordering::Greater => {}
            }
            right += 1;
        }
        while left > 0 {
            match key(&rows[left - 1]).cmp(&pivot) {
                Ordering::Greater => break,
                Ordering::Equal => {
                    start -= 1;
                    rows.swap(left - 1, start);
                }
                Ordering::Less => {}
            }
            left -= 1;
        }
        match (left > 0, right <= end) {
            (false, false) => return (start, stop),
            (true, true) => {
                left -= 1;
                rows.swap(left, right);
                right += 1;
            }
            (false, true) => {
                if stop != right {
                    rows.swap(start, stop);
                }
                rows.swap(start, right);
                start += 1;
                stop += 1;
                right += 1;
            }
            (true, false) => {
                left -= 1;
                start -= 1;
                stop -= 1;
                rows.swap(left, start);
                rows.swap(start, stop);
            }
        }
    }
}

#[test]
fn allocation_ties_across_the_insertion_sort_limit() {
    for n in [32, 33, 41, 42, 60, 100, 255] {
        let mut rows: Vec<_> = (0..n).collect();
        rank(&mut rows, |&i| i % 2);
        assert!(rows.windows(2).all(|p| p[0] % 2 <= p[1] % 2));
        if n == 32 {
            assert_eq!(rows[1], 2);
        }
        if n == 33 {
            assert_ne!(rows[1], 2);
        }
        rows.sort_unstable();
        assert!(rows.into_iter().eq(0..n));
    }
}
