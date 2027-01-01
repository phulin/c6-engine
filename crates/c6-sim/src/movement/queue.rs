//! Reusable open sets. Entries reference immutable search labels, so a later
//! improvement cannot alter a previously recorded path.
/// XP2 inserts from whichever end of the open list has a closer
/// total score. At equal distance the cheaper end wins. This governs
/// whether a newly inserted equal key precedes an older one.
#[inline]
pub(crate) fn insertion<T>(
    open: &[(u32, T)],
    key: (u32, u32),
    known: impl Fn(&(u32, T)) -> u32,
) -> usize {
    let (Some(tail), Some(head)) = (open.first(), open.last()) else {
        return 0;
    };
    // Read the node record only for a tie. The sorted totals live
    // directly in the open list, including for trade and influence.
    if key.0 > tail.0 || key.0 == tail.0 && key.1 > known(tail) {
        return 0;
    }
    if key.0 < head.0 || key.0 == head.0 && key.1 < known(head) {
        return open.len();
    }
    let from_tail = (tail.0.abs_diff(key.0) as f32) < (head.0.abs_diff(key.0) as f32);
    // A decrease preserves equal totals even if it leaves their known
    // costs out of order. Binary search only the totals, then walk the
    // tied entries from the same end as AddToOpen (Standard 43, 107789).
    if from_tail {
        let mut i = open.partition_point(|entry| entry.0 > key.0);
        while i < open.len() && open[i].0 == key.0 && known(&open[i]) > key.1 {
            i += 1;
        }
        i
    } else {
        let mut i = open.partition_point(|entry| entry.0 >= key.0);
        while i > 0 && open[i - 1].0 == key.0 && known(&open[i - 1]) < key.1 {
            i -= 1;
        }
        i
    }
}

/// Decreasing a key passes strictly larger totals only. In particular
/// this preserves earlier equal-cost arrivals during a route improvement.
pub(crate) fn decrease<T>(open: &mut [T], index: usize, total: u32, score: impl Fn(&T) -> u32) {
    let end = index + 1 + open[index + 1..].partition_point(|node| score(node) > total);
    open[index..end].rotate_left(1);
}

#[derive(Clone, Debug, Default)]
pub(super) struct Heap(Vec<(u64, u32)>);

impl Heap {
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn push(&mut self, key: u64, id: u32) {
        // Stable final tie after total and known cost, without truncating the id.
        let item = (key, !id);
        let mut i = self.0.len();
        self.0.push(item);
        while i > 0 {
            let parent = (i - 1) / 4;
            if self.0[parent] <= item {
                break;
            }
            self.0[i] = self.0[parent];
            i = parent;
        }
        self.0[i] = item;
    }
    pub fn pop(&mut self) -> Option<u32> {
        let id = !self.0.first()?.1;
        let last = self.0.pop()?;
        if !self.0.is_empty() {
            let mut i = 0;
            while 4 * i + 1 < self.0.len() {
                let first = 4 * i + 1;
                let mut best = first;
                for child in first + 1..(first + 4).min(self.0.len()) {
                    if self.0[child] < self.0[best] {
                        best = child;
                    }
                }
                if last <= self.0[best] {
                    break;
                }
                self.0[i] = self.0[best];
                i = best;
            }
            self.0[i] = last;
        }
        Some(id)
    }
}

/// Bounded Dial queue with a bit per nonempty Q8 bucket. No rounding to
/// quarter points, even for an arbitrary remaining MP or embark exit charge.
#[derive(Clone, Debug, Default)]
pub(super) struct Dial {
    // Intrusive chains indexed by the unique label id. Only four bytes
    // per bucket, no separate Vec allocation for each new Q8 distance.
    heads: Vec<u32>,
    next: Vec<u32>,
    words: Vec<u64>,
    cursor: usize,
    end: usize,
}
impl Dial {
    pub fn reset(&mut self, count: usize) {
        // Early-stopped queries may leave live buckets.
        while self.pop().is_some() {}
        if self.heads.len() < count {
            self.heads.resize(count, u32::MAX);
            self.words.resize(count.div_ceil(64), 0);
        }
        self.end = 0;
        self.cursor = 0;
    }
    pub fn push(&mut self, cost: usize, id: u32) {
        // Per-step costs can extend the last movement bucket.
        if cost >= self.heads.len() {
            self.heads.resize(cost + 1, u32::MAX);
            self.words.resize(cost / 64 + 1, 0);
        }
        if id as usize >= self.next.len() {
            self.next.resize(id as usize + 1, u32::MAX);
        }
        self.next[id as usize] = self.heads[cost];
        self.heads[cost] = id;
        let word = cost >> 6;
        self.words[word] |= 1 << (cost & 63);
        self.end = self.end.max(word + 1);
        self.cursor = self.cursor.min(word);
    }
    pub fn pop(&mut self) -> Option<u32> {
        while self.cursor < self.end {
            let word = &mut self.words[self.cursor];
            if *word != 0 {
                let i = (self.cursor << 6) + word.trailing_zeros() as usize;
                let id = self.heads[i];
                self.heads[i] = self.next[id as usize];
                if self.heads[i] == u32::MAX {
                    *word &= *word - 1;
                }
                return Some(id);
            }
            self.cursor += 1;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn insertion_after_a_decrease_stops_at_the_first_tie_from_the_nearer_end() {
        // A full node (1875 in Standard 43) moves across a larger total
        // but stays behind the partial nodes when read from the cheap end.
        let mut open = [(12, 12), (11, 11), (10, 12), (10, 12), (10, 10), (0, 0)];
        open[0] = (10, 10);
        decrease(&mut open, 0, 10, |entry| entry.0);
        assert_eq!(open[1], (10, 10));
        // An equally priced newcomer stops at that full node, before
        // reaching the partial nodes with higher known costs.
        assert_eq!(insertion(&open, (10, 10), |entry| entry.1), 1);
        open[0] = (30, 30);
        assert_eq!(insertion(&open, (10, 10), |entry| entry.1), 5);
        assert_eq!(insertion(&open, (10, 11), |entry| entry.1), 4);
    }

    #[test]
    fn queues_match_sorted_integer_keys() {
        let mut heap = Heap::default();
        let mut dial = Dial::default();
        dial.reset(1025);
        let mut keys = Vec::new();
        for id in 0..4096u32 {
            let k = id.wrapping_mul(0x9e3779b9) % 1025;
            heap.push(k as u64, id);
            dial.push(k as usize, id);
            keys.push((k, !id));
        }
        keys.sort_unstable();
        for (_, id) in keys {
            assert_eq!(heap.pop(), Some(!id));
            assert_eq!(dial.pop(), Some(!id));
        }
        assert_eq!(heap.pop(), None);
        assert_eq!(dial.pop(), None);
        dial.push(1024, 1);
        dial.reset(4);
        assert_eq!(dial.pop(), None);
    }
}
