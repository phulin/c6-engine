//! XP2 descending priority for native collections. Ties retain their input
//! order inside small runs, but can swap across a median partition.
pub(crate) fn descending<T, K: Ord>(rows: &mut [T], score: impl Fn(&T) -> K + Copy) {
    if rows.len() > 1 {
        partition(rows, 2 * rows.len().ilog2(), score);
    }
}

fn partition<T, K: Ord>(rows: &mut [T], budget: u32, score: impl Fn(&T) -> K + Copy) {
    if budget == 0 {
        heap_sort(rows, score);
    } else if rows.len() <= 28 {
        rows.sort_by_key(|r| std::cmp::Reverse(score(r)));
    } else {
        let mut sample = [
            score(&rows[0]),
            score(&rows[rows.len() / 2]),
            score(&rows[rows.len() - 1]),
        ];
        sample.sort_unstable();
        let [_, pivot, _] = sample;
        let (mut lo, mut hi) = (0, rows.len() - 1);
        loop {
            while score(&rows[lo]) > pivot {
                lo += 1;
            }
            while score(&rows[hi]) < pivot {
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
        partition(greater, budget - 1, score);
        partition(lesser, budget - 1, score);
    }
}

// An exhausted partition budget switches to a min-heap. Equal children
// promote the right child first, including equal scores at the root.
pub(crate) fn heap_sort<T, K: Ord>(rows: &mut [T], score: impl Fn(&T) -> K + Copy) {
    fn repair<T, K: Ord>(rows: &mut [T], top: usize, score: impl Fn(&T) -> K) {
        let mut hole = top;
        while hole * 2 + 1 < rows.len() {
            let left = hole * 2 + 1;
            let right = left + 1;
            let next = if right < rows.len() && score(&rows[right]) <= score(&rows[left]) {
                right
            } else {
                left
            };
            rows.swap(hole, next);
            hole = next;
        }
        while hole > top {
            let parent = (hole - 1) / 2;
            if score(&rows[hole]) >= score(&rows[parent]) {
                break;
            }
            rows.swap(parent, hole);
            hole = parent;
        }
    }
    for top in (0..rows.len() / 2).rev() {
        repair(rows, top, score);
    }
    for end in (1..rows.len()).rev() {
        rows.swap(0, end);
        repair(&mut rows[..end], 0, score);
    }
}
