//! TradeAI takes the first legal bid after sorting descending. XP2
//! preserves ties within runs up to 32. Its larger partitions can move
//! equal bids past one another, including those later rejected at dispatch.

use std::ops::Range;

pub(super) fn order<T>(bids: &mut [(i32, T)]) {
    let budget = bids.len();
    rank(bids, budget);
}

fn rank<T>(bids: &mut [(i32, T)], budget: usize) {
    if bids.len() <= 32 {
        bids.sort_by_key(|x| std::cmp::Reverse(x.0));
    } else if budget == 0 {
        heap(bids);
    } else {
        let equal = partition(bids);
        let reduced = budget / 2 + budget / 4;
        rank(&mut bids[..equal.start], reduced);
        rank(&mut bids[equal.end..], reduced);
    }
}

fn sample<T>(bids: &mut [(i32, T)], a: usize, b: usize, c: usize) {
    for (i, j) in [(a, b), (b, c), (a, b)] {
        if bids[i].0 < bids[j].0 {
            bids.swap(i, j);
        }
    }
}

/// Group ties around the sampled middle bid. Scan the high-index side
/// first. When just one side has out-of-place bids left, each exchange
/// shifts the tied block one position towards the opposite end.
fn partition<T>(bids: &mut [(i32, T)]) -> Range<usize> {
    let end = bids.len();
    let mid = end / 2;
    let last = end - 1;
    if end >= 42 {
        let d = end / 8;
        for center in [d, mid, last - d] {
            sample(bids, center - d, center, center + d);
        }
        sample(bids, d, mid, last - d);
    } else {
        sample(bids, 0, mid, last);
    }
    let pivot = bids[mid].0;
    let mut ties = mid..mid + 1;
    let (mut l, mut r) = (mid, mid + 1);
    loop {
        while r < end && bids[r].0 <= pivot {
            if bids[r].0 == pivot {
                bids.swap(r, ties.end);
                ties.end += 1;
            }
            r += 1;
        }
        while l > 0 && bids[l - 1].0 >= pivot {
            l -= 1;
            if bids[l].0 == pivot {
                ties.start -= 1;
                bids.swap(l, ties.start);
            }
        }
        match (l == 0, r == end) {
            (true, true) => return ties,
            (true, false) => {
                if r != ties.end {
                    bids.swap(ties.start, ties.end);
                }
                bids.swap(ties.start, r);
                ties.start += 1;
                ties.end += 1;
                r += 1;
            }
            (false, true) => {
                l -= 1;
                ties.start -= 1;
                ties.end -= 1;
                bids.swap(l, ties.start);
                bids.swap(ties.start, ties.end);
            }
            (false, false) => {
                l -= 1;
                bids.swap(l, r);
                r += 1;
            }
        }
    }
}

// When the partition budget runs out, drain a min heap. Promote the
// right child on ties, descending all the way before correcting upward.
fn heap<T>(bids: &mut [(i32, T)]) {
    fn sift<T>(a: &mut [(i32, T)], root: usize) {
        let mut i = root;
        while i < a.len() / 2 {
            let left = 2 * i + 1;
            let child = left + usize::from(left + 1 < a.len() && a[left + 1].0 <= a[left].0);
            a.swap(i, child);
            i = child;
        }
        while i > root && a[i].0 < a[(i - 1) / 2].0 {
            a.swap(i, (i - 1) / 2);
            i = (i - 1) / 2;
        }
    }
    for root in (0..bids.len() / 2).rev() {
        sift(bids, root);
    }
    for i in (1..bids.len()).rev() {
        bids.swap(0, i);
        sift(&mut bids[..i], 0);
    }
}

#[test]
fn trade_rank_ties_follow_xp2_partition_and_heap_order() {
    // Ordered destination IDs from XP2's descending comparator. If
    // destination 1 is blocked, the 33rd bid changes the winner to 29.
    for (count, budget, first_two, digest) in [
        (32, 32, [1, 8], 4771095256581036528_u64),
        (33, 33, [1, 29], 7889451848436559632),
        (41, 41, [1, 8], 910693436322369076),
        (42, 42, [1, 29], 5635761391366733405),
        (33, 0, [15, 29], 14973999052811384336),
    ] {
        let mut bids: Vec<_> = (0..count).map(|id| ((11 * id + id / 7) % 6, id)).collect();
        rank(&mut bids, budget);
        assert_eq!([bids[0].1, bids[1].1], first_two);
        assert_eq!(
            bids.iter().fold(0_u64, |a, &(_, id)| a
                .wrapping_mul(257)
                .wrapping_add(id as u64)),
            digest
        );
    }
    let mut bids: Vec<_> = (0..120).map(|id| ((11 * id + id / 7) % 6, id)).collect();
    order(&mut bids);
    assert_eq!(
        bids.iter().fold(0_u64, |a, &(_, id)| a
            .wrapping_mul(257)
            .wrapping_add(id as u64)),
        2797489667162126820
    );
}
