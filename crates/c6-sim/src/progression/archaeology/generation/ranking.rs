//! Site ties affect the random-era draws and which plots survive the cutoff.
//! Linux XP2 starts from ascending plot indices, partitions by descending
//! priority, and preserves each small partition's remaining tie order.
use super::Candidate;

pub(super) fn rank(rows: &mut [Candidate]) {
    if rows.is_empty() {
        return;
    }
    rows.sort_unstable_by_key(|r| r.plot);
    partition(rows, 2 * rows.len().ilog2());
}

fn partition(rows: &mut [Candidate], budget: u32) {
    if budget == 0 {
        heap_sort(rows);
    } else if rows.len() <= 28 {
        rows.sort_by_key(|r| std::cmp::Reverse(r.score));
    } else {
        let mut sample = [
            rows[0].score,
            rows[rows.len() / 2].score,
            rows[rows.len() - 1].score,
        ];
        sample.sort_unstable();
        let pivot = sample[1];
        let (mut lo, mut hi) = (0, rows.len() - 1);
        loop {
            while rows[lo].score > pivot {
                lo += 1;
            }
            while rows[hi].score < pivot {
                hi -= 1;
            }
            if hi <= lo {
                break;
            }
            rows.swap(lo, hi);
            lo += 1;
            hi -= 1;
        }
        let (greater, lesser) = rows.split_at_mut(lo);
        partition(greater, budget - 1);
        partition(lesser, budget - 1);
    }
}

// An exhausted partition budget switches to a min-heap. Equal children
// promote the right child first, including equal scores at the root.
fn heap_sort(rows: &mut [Candidate]) {
    fn repair(rows: &mut [Candidate], top: usize) {
        let mut hole = top;
        while hole * 2 + 1 < rows.len() {
            let left = hole * 2 + 1;
            let right = left + 1;
            let next = if right < rows.len() && rows[right].score <= rows[left].score {
                right
            } else {
                left
            };
            rows.swap(hole, next);
            hole = next;
        }
        while hole > top {
            let parent = (hole - 1) / 2;
            if rows[hole].score >= rows[parent].score {
                break;
            }
            rows.swap(parent, hole);
            hole = parent;
        }
    }
    for top in (0..rows.len() / 2).rev() {
        repair(rows, top);
    }
    for end in (1..rows.len()).rev() {
        rows.swap(0, end);
        repair(&mut rows[..end], 0);
    }
}

#[test]
fn priority_ties_crossing_the_partition_threshold() {
    use c6_core::PlotId;
    for n in [28, 29, 56] {
        let mut rows: Vec<_> = (0..n)
            .rev()
            .map(|i| Candidate {
                plot: PlotId::new(i),
                score: 10,
                record: None,
            })
            .collect();
        rank(&mut rows);
        let order = rows.iter().map(|r| r.plot.raw()).collect::<Vec<_>>();
        let expected: Vec<_> = if n <= 28 {
            (0..n).collect()
        } else {
            (0..n).rev().collect()
        };
        assert_eq!(order, expected);
    }
}
