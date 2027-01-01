use super::*;
use crate::movement::queue::{decrease, insertion};

#[test]
fn grouped_totals_match_flat_queue_through_waits_and_decreases() {
    let mut queue = Queue::default();
    let mut flat: Vec<(u32, u32)> = vec![];
    // Exercise a single total, both ends of a range, and saturation.
    for span in [1, 7, 41] {
        queue.clear();
        for k in 0..512u32 {
            let bits = k.wrapping_mul(0x9e37_79b9);
            let score = if span == 41 && k % 9 == 0 {
                i32::MAX as u32
            } else {
                (bits % span) * 1000
            };
            let remaining = Mp::from_q8((bits >> 16) % 5);
            let mut node = Node {
                at: Arrival {
                    plot: PlotId::new(k),
                    turn: 0,
                    remaining,
                    unit_remaining: None,
                    exit_cost: Mp::ZERO,
                    embarked: false,
                    tunnel: false,
                    can_stop: true,
                    land_remaining: None,
                },
                parent: NONE,
                known: score,
                total: score,
                water_stop: false,
                skip_wait: false,
            };
            let wait = !remaining.is_zero();
            let id = queue.push(node, wait);
            for j in id..=id + u32::from(wait) {
                let cost = if j == id {
                    score
                } else {
                    add(score, remaining.q8() * PRICE_SCALE)
                };
                assert_eq!(queue.nodes[j as usize].known, cost);
                let i = insertion(&flat, (score, cost), |&(_, n)| {
                    queue.nodes[n as usize].known
                });
                flat.insert(i, (score, j));
            }
            if score > 0 && k % 3 == 0 {
                node.total = (bits >> 8) % (score / 1000) * 1000;
                node.known = node.total;
                queue.improve(id, node);
                let i = flat.iter().position(|&(_, n)| n == id).unwrap();
                flat[i].0 = node.total;
                decrease(&mut flat, i, node.total, |e| e.0);
            }
            if k % 2 == 0 {
                assert_eq!(queue.pop().map(|(id, n)| (n.total, id)), flat.pop());
            }
        }
        while let Some(expected) = flat.pop() {
            let (id, n) = queue.pop().unwrap();
            assert_eq!((n.total, id), expected);
        }
        assert!(queue.pop().is_none());
    }
}
