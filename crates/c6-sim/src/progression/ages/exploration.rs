//! Contacts, discoveries and commercial networks.
use super::{Moment, record_with_rules as record};
use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::state::{GameState, MomentKey, PlayerKind};
use c6_core::{BitMask64, CityId, NaturalWonderKind, PlayerId, UnitId};
use c6_rules::CompiledRules;

fn major(s: &GameState, id: PlayerId) -> bool {
    s.players()
        .get(id)
        .is_some_and(|p| p.kind == PlayerKind::Major)
}

pub(crate) fn contact(r: &CompiledRules, w: &mut WorldMut<'_>, a: PlayerId, b: PlayerId) {
    let s = w.state();
    if !major(s, a) || !major(s, b) {
        return;
    }
    let mut living = BitMask64::EMPTY;
    for (id, p) in s.players().iter() {
        if p.alive && p.kind == PlayerKind::Major {
            living.insert(id.index());
        }
    }
    let mut complete = BitMask64::EMPTY;
    for i in living.iter_ones() {
        let mut met = s.diplomacy().met_mask(PlayerId::new(i as u32));
        met.insert(i);
        if met.0 & living.0 == living.0 {
            complete.insert(i);
        }
    }
    // Simultaneous completions share the world-first award. Only other
    // living majors can remove it, even if an eliminated player met all.
    let first = complete.0 & !(BitMask64::bit(a.index()).0 | BitMask64::bit(b.index()).0) == 0;
    for actor in [a, b] {
        let moment = if complete.contains(actor.index()) {
            Moment::MetEveryone { world_first: first }
        } else {
            Moment::MetMajor
        };
        record(r, w, actor, moment);
    }
}

pub(crate) fn post(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    city: CityId,
    owner: PlayerId,
) {
    let s = w.state();
    if owner == actor
        || s.players()
            .get(owner)
            .is_none_or(|p| p.kind == PlayerKind::CityState)
    {
        return;
    }
    // Other posts in the destination empire suppress the event, even
    // inactive ones. The same rule applies to testing the whole network.
    let post = |id| {
        s.cities()
            .get(id)
            .is_some_and(|c| c.trading_posts.contains(actor.index()))
    };
    if s.players()
        .get(owner)
        .unwrap()
        .cities
        .iter()
        .any(|&id| id != city && post(id))
    {
        return;
    }
    let complete = s
        .players()
        .iter()
        .filter(|(id, p)| *id != actor && p.alive && p.kind == PlayerKind::Major)
        .all(|(_, p)| p.cities.iter().copied().any(post));
    let key = if complete {
        MomentKey::PostInEveryEmpire
    } else {
        MomentKey::ForeignPost(owner)
    };
    record(r, w, actor, Moment::First(key));
}

/// Plot contents are inspected after diplomatic contact on that plot,
/// before the next introduction in the footprint. Either discovery can
/// change the set of boosts available for the next city-state quest.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Discovery {
    geography: Option<c6_core::PlotId>,
    continent: Option<u8>,
    wonder: Option<NaturalWonderKind>,
    witness: Option<UnitId>,
    circumnavigated: bool,
}

impl Discovery {
    pub(crate) fn apply(self, r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
        // Naming consumes a synchronized draw. Process it in sight order,
        // after contact on this tile (Standard 44, 253608).
        if let Some(plot) = self.geography {
            crate::world::geography::discover(r, w, actor, plot);
        }
        let quest = |w: &mut WorldMut<'_>| {
            super::quests::award(r, w, actor, crate::state::EraQuest::MapDiscovery)
        };
        if let Some(id) = self.continent {
            let key = MomentKey::DiscoveredContinent(id);
            let first =
                !w.state().history().iter().any(|&(p, key)| {
                    p == actor && matches!(key, MomentKey::DiscoveredContinent(_))
                });
            // OnFindNewContinent checks only ever-alive major rivals.
            let world_first = !first
                && !w
                    .state()
                    .history()
                    .iter()
                    .any(|&(p, k)| k == key && major(w.state(), p));
            if w.remember_moment(actor, key) {
                quest(w);
                if !first {
                    if world_first {
                        record(r, w, actor, Moment::NewContinent);
                    }
                    if let Some(b) = &r.boosts {
                        crate::progression::boost_civic(r, w, actor, b.continent);
                    }
                }
            }
        }
        if let Some(wonder) = self.wonder
            && !w
                .state()
                .history()
                .contains(&(actor, MomentKey::DiscoveredWonder(wonder)))
        {
            // ViewPlotContents latches the feature for every observer, even
            // on a map reveal. Later tiles of the same wonder do not fire
            // OnFindWonder or grant a second unit experience.
            let key = MomentKey::DiscoveredWonder(wonder);
            let is_major = major(w.state(), actor);
            if is_major {
                gossip::notify(w, Gossip::Discovery(wonder), actor, None);
                record(r, w, actor, Moment::First(key));
                quest(w);
            } else {
                w.remember_moment(actor, key);
            }
            if let Some(b) = &r.boosts {
                crate::progression::boost_tech(r, w, actor, b.natural_wonder);
            }
            if is_major
                && w.state()
                    .has_city_state_bonus(actor, c6_rules::CityState::Kandy)
            {
                crate::progression::works::relic(
                    r,
                    w,
                    actor,
                    UnitId::NONE,
                    crate::state::works::RelicSource::NaturalWonder,
                );
            }
            // Unit sight checks the feature transition after visibility
            // changes return, independently of major-only history rewards.
            if let Some(unit) = self.witness {
                crate::progression::experience::recon(r, w, unit, 10);
            }
        }
        if self.circumnavigated {
            record(r, w, actor, Moment::First(MomentKey::Circumnavigated));
        }
    }
}

#[derive(Default)]
pub(crate) struct Discoveries {
    minor: bool,
    wonders: BitMask64,
    continents: [BitMask64; 4],
    #[cfg(test)]
    pending: Vec<Discovery>,
    first_gap: Option<usize>,
}
impl Discoveries {
    pub(crate) fn start(s: &GameState, actor: PlayerId) -> Option<Self> {
        match s.players().get(actor)?.kind {
            PlayerKind::Major => Some(Self {
                first_gap: (!s.history().contains(&(actor, MomentKey::Circumnavigated)))
                    .then_some(0),
                ..Self::default()
            }),
            PlayerKind::CityState => Some(Self {
                minor: true,
                ..Self::default()
            }),
            _ => None,
        }
    }

    pub(crate) fn observe(
        &mut self,
        known: impl Fn(usize) -> bool,
        b: &crate::state::Board,
        i: usize,
        visible: bool,
        witness: Option<UnitId>,
    ) -> Option<Discovery> {
        let plot = c6_core::PlotId::new(i as u32);
        let geography = (!self.minor
            && witness.is_some()
            && (b.has_any_river(plot)
                || b.feature(plot) == c6_rules::Feature::Volcano
                || b.territory(plot).is_some_and(|t| t.name.is_none())))
        .then_some(plot);
        // Mapping can discover wonders. Continents require visibility,
        // including on previously surveyed terrain.
        let c = b.continent(plot);
        let continent =
            (visible && c != 0 && self.continents[usize::from(c) / 64].insert(usize::from(c) % 64))
                .then_some(c);
        let mut wonder = None;
        let mut circumnavigated = false;
        if !known(i) {
            // ViewPlotContents checks all explored columns on a first
            // visible reveal only. A later fog copy in the same exchange
            // cannot qualify this tile. Earlier columns stay covered for
            // the rest of the batch, including during a sight rebuild.
            if visible && let Some(mut x) = self.first_gap {
                let width = usize::from(b.geometry().width());
                while x < width
                    && (x..b.plot_count())
                        .step_by(width)
                        .any(|j| j == i || known(j))
                {
                    x += 1;
                }
                circumnavigated = x == width;
                self.first_gap = (!circumnavigated).then_some(x);
            }
            wonder = b
                .natural_wonder(plot)
                .filter(|k| self.wonders.insert(k.index()));
        }
        (geography.is_some() || continent.is_some() || wonder.is_some() || circumnavigated)
            .then_some(Discovery {
                geography,
                circumnavigated,
                continent,
                wonder,
                witness,
            })
    }

    #[cfg(test)]
    pub(crate) fn visit(
        &mut self,
        discovered: &c6_core::BitSet,
        b: &crate::state::Board,
        i: usize,
        visible: bool,
    ) {
        if let Some(found) = self.observe(|j| discovered.contains(j), b, i, visible, None) {
            self.pending.push(found);
        }
    }

    #[cfg(test)]
    pub(crate) fn finish(self, r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
        for found in self.pending {
            found.apply(r, w, actor);
        }
    }
}
