//! Site ties affect the random-era draws and which plots survive the cutoff.
//! Linux XP2 starts from ascending plot indices, partitions by descending
//! priority, and preserves each small partition's remaining tie order.
use super::Candidate;

pub(super) fn rank(rows: &mut [Candidate]) {
    rows.sort_unstable_by_key(|r| r.plot);
    crate::progression::ranking::descending(rows, |row| row.score);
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
