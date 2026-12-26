//! HavokScript's descending table.sort order. Equal-score swaps affect
//! subsequent draws in the wonder, coastal and resource placement passes.

pub(super) fn rank<T, K: Copy + PartialOrd>(mut items: &mut [(T, K)]) {
    while items.len() > 1 {
        let last = items.len() - 1;
        if items[0].1 < items[last].1 {
            items.swap(0, last);
        }
        if last == 1 {
            return;
        }
        let mid = last / 2;
        // The median swaps with an equal endpoint, preferring the left.
        if items[mid].1 >= items[0].1 {
            items.swap(mid, 0);
        } else if items[mid].1 <= items[last].1 {
            items.swap(mid, last);
        }
        if last == 2 {
            return;
        }

        // Partition the interior around a copy of the median. The endpoints
        // bound both scans. Exclude a possible central singleton.
        let pivot = items[mid].1;
        let mut i = 1;
        let mut j = last - 1;
        while i <= j {
            while items[i].1 > pivot {
                i += 1;
            }
            while items[j].1 < pivot {
                j -= 1;
            }
            if i <= j {
                items.swap(i, j);
                i += 1;
                j -= 1;
            }
        }
        // The partitions are disjoint. Recurse on the smaller one to
        // bound stack depth even on a skewed distribution.
        let (left, right) = items.split_at_mut(i);
        let left = &mut left[..=j];
        if left.len() < right.len() {
            rank(left);
            items = right;
        } else {
            rank(right);
            items = left;
        }
    }
}

#[test]
fn equal_scores_keep_the_linux_havokscript_permutation() {
    let ordered = |values: &[i32]| {
        let mut pairs: Vec<_> = values.iter().copied().enumerate().collect();
        rank(&mut pairs);
        pairs.into_iter().map(|(i, _)| i).collect::<Vec<_>>()
    };
    assert_eq!(ordered(&[0; 3]), [1, 0, 2]);
    assert_eq!(ordered(&[0; 7]), [5, 3, 4, 0, 1, 2, 6]);
    assert_eq!(
        ordered(&[1, 2, 2, 3, 2, 1, 0, 0, 1, 2]),
        [3, 4, 9, 1, 2, 8, 0, 5, 7, 6]
    );
    assert_eq!(
        ordered(&[2, 1, 1, 2, 1, 1, 2, 1, 1, 2, 1]),
        [0, 3, 6, 9, 8, 7, 2, 1, 10, 4, 5]
    );
}
