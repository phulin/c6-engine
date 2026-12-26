//! Flat N x N diplomacy matrix with O(1) bitmask fast-paths for war/contact checks.

use c6_core::{BitMask64, PlayerId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relation {
    pub met: bool,
    pub at_war: bool,
    pub open_borders: bool,
    pub friendship: bool,
    pub alliance: bool,
    pub grievances: i32,
    pub peace_until: u32,
    pub war_declared_turn: u32,
    /// Envoys sent by `a` to city-state `b` (stored asymmetrically on `(a, b)`).
    pub envoys_sent: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiplomacyMatrix {
    stride: usize,
    cells: Vec<Relation>,
    war_masks: Vec<BitMask64>,
    met_masks: Vec<BitMask64>,
    open_borders_masks: Vec<BitMask64>,
}

impl DiplomacyMatrix {
    pub fn new(player_count: usize) -> Self {
        assert!(player_count <= 64, "bitmask fast-path supports up to 64 players");
        Self {
            stride: player_count,
            cells: vec![Relation::default(); player_count * player_count],
            war_masks: vec![BitMask64::EMPTY; player_count],
            met_masks: vec![BitMask64::EMPTY; player_count],
            open_borders_masks: vec![BitMask64::EMPTY; player_count],
        }
    }

    pub fn ensure_player(&mut self, id: PlayerId) {
        let needed = id.index() + 1;
        if needed <= self.stride {
            return;
        }
        assert!(needed <= 64, "bitmask fast-path supports up to 64 players");
        let old_stride = self.stride;
        let mut next = vec![Relation::default(); needed * needed];
        for r in 0..old_stride {
            for c in 0..old_stride {
                next[r * needed + c] = self.cells[r * old_stride + c];
            }
        }
        self.cells = next;
        self.stride = needed;
        self.war_masks.resize(needed, BitMask64::EMPTY);
        self.met_masks.resize(needed, BitMask64::EMPTY);
        self.open_borders_masks.resize(needed, BitMask64::EMPTY);
    }

    #[inline]
    fn idx(&self, a: PlayerId, b: PlayerId) -> usize {
        a.index() * self.stride + b.index()
    }

    #[inline]
    pub fn get(&self, a: PlayerId, b: PlayerId) -> Relation {
        let ai = a.index();
        let bi = b.index();
        if ai >= self.stride || bi >= self.stride {
            return Relation::default();
        }
        self.cells[ai * self.stride + bi]
    }

    /// 1-cycle O(1) war check via pre-maintained bitmask.
    #[inline]
    pub fn at_war(&self, a: PlayerId, b: PlayerId) -> bool {
        let ai = a.index();
        ai < self.stride && self.war_masks[ai].contains(b.index())
    }

    #[inline]
    pub fn has_met(&self, a: PlayerId, b: PlayerId) -> bool {
        let ai = a.index();
        ai < self.stride && self.met_masks[ai].contains(b.index())
    }

    /// True if `visitor` has open borders inside `host`'s territory.
    #[inline]
    pub fn has_open_borders(&self, host: PlayerId, visitor: PlayerId) -> bool {
        let hi = host.index();
        hi < self.stride && self.open_borders_masks[hi].contains(visitor.index())
    }

    #[inline]
    pub fn war_mask(&self, a: PlayerId) -> BitMask64 {
        self.war_masks
            .get(a.index())
            .copied()
            .unwrap_or(BitMask64::EMPTY)
    }

    #[inline]
    pub fn met_mask(&self, a: PlayerId) -> BitMask64 {
        self.met_masks
            .get(a.index())
            .copied()
            .unwrap_or(BitMask64::EMPTY)
    }

    pub(crate) fn set_met(&mut self, a: PlayerId, b: PlayerId) {
        if a == b {
            return;
        }
        self.ensure_player(a);
        self.ensure_player(b);
        let ab = self.idx(a, b);
        let ba = self.idx(b, a);
        self.cells[ab].met = true;
        self.cells[ba].met = true;
        self.met_masks[a.index()].insert(b.index());
        self.met_masks[b.index()].insert(a.index());
    }

    pub(crate) fn set_war(&mut self, a: PlayerId, b: PlayerId, at_war: bool, turn: u32) {
        if a == b {
            return;
        }
        self.ensure_player(a);
        self.ensure_player(b);
        let ab = self.idx(a, b);
        let ba = self.idx(b, a);
        self.cells[ab].at_war = at_war;
        self.cells[ba].at_war = at_war;
        if at_war {
            self.cells[ab].met = true;
            self.cells[ba].met = true;
            self.cells[ab].open_borders = false;
            self.cells[ba].open_borders = false;
            self.cells[ab].friendship = false;
            self.cells[ba].friendship = false;
            self.cells[ab].alliance = false;
            self.cells[ba].alliance = false;
            self.cells[ab].war_declared_turn = turn;
            self.cells[ba].war_declared_turn = turn;
            self.war_masks[a.index()].insert(b.index());
            self.war_masks[b.index()].insert(a.index());
            self.met_masks[a.index()].insert(b.index());
            self.met_masks[b.index()].insert(a.index());
            self.open_borders_masks[a.index()].remove(b.index());
            self.open_borders_masks[b.index()].remove(a.index());
        } else {
            self.cells[ab].peace_until = turn + 10;
            self.cells[ba].peace_until = turn + 10;
            self.war_masks[a.index()].remove(b.index());
            self.war_masks[b.index()].remove(a.index());
        }
    }

    pub(crate) fn set_open_borders(&mut self, host: PlayerId, visitor: PlayerId, open: bool) {
        if host == visitor {
            return;
        }
        self.ensure_player(host);
        self.ensure_player(visitor);
        let hv = self.idx(host, visitor);
        self.cells[hv].open_borders = open;
        if open {
            self.open_borders_masks[host.index()].insert(visitor.index());
        } else {
            self.open_borders_masks[host.index()].remove(visitor.index());
        }
    }

    pub(crate) fn add_envoys(&mut self, sender: PlayerId, city_state: PlayerId, delta: u16) {
        self.ensure_player(sender);
        self.ensure_player(city_state);
        let idx = self.idx(sender, city_state);
        self.cells[idx].envoys_sent = self.cells[idx].envoys_sent.saturating_add(delta);
    }

    pub(crate) fn add_grievances(&mut self, against: PlayerId, victim: PlayerId, amount: i32) {
        self.ensure_player(against);
        self.ensure_player(victim);
        let idx = self.idx(against, victim);
        self.cells[idx].grievances = self.cells[idx].grievances.saturating_add(amount);
    }
}
