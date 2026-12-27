//! Contacts, discoveries and commercial networks.
use super::{Moment, record_with_rules as record};
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use c6_core::{BitMask64, CityId, NaturalWonderKind, PlayerId, UnitId};
use c6_rules::CompiledRules;
use c6_state::{GameState, MomentKey, PlayerKind, WorldMut};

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

/// Batch distinct features before publishing discovery effects. Sight
/// remembers plots. History retains feature identities across terrain edits.
#[derive(Default)]
pub(crate) struct Discoveries {
    wonders: BitMask64,
    hazard_sites: Vec<c6_core::PlotId>,
    // Sparse because most sight batches reveal no natural wonders.
    witnesses: Vec<(NaturalWonderKind, UnitId)>,
    continents: [BitMask64; 4],
    first_continent: Option<u8>,
    new_visible: bool,
}
impl Discoveries {
    pub(crate) fn start(s: &GameState, actor: PlayerId) -> Option<Self> {
        major(s, actor).then(Self::default)
    }

    /// Mapping and shared vision do not run Unit::Sight's discovery hook.
    /// Direct sight can still name a previously mapped river or volcano.
    pub(crate) fn unit_sight(
        &mut self,
        b: &c6_state::Board,
        plot: c6_core::PlotId,
        unit: UnitId,
        first: bool,
    ) {
        if b.has_any_river(plot) || b.feature(plot) == c6_rules::Feature::Volcano {
            self.hazard_sites.push(plot);
        }
        if first
            && let Some(wonder) = b.natural_wonder(plot)
            && !self.witnesses.iter().any(|&(k, _)| k == wonder)
        {
            self.witnesses.push((wonder, unit));
        }
    }

    pub(crate) fn visit(
        &mut self,
        discovered: &c6_core::BitSet,
        b: &c6_state::Board,
        i: usize,
        visible: bool,
    ) {
        let plot = c6_core::PlotId::new(i as u32);
        // Mapping terrain alone can discover wonders. Continents require
        // visibility, even if this plot has been surveyed before.
        if visible {
            let c = b.continent(plot);
            if c != 0 {
                self.first_continent.get_or_insert(c);
                self.continents[usize::from(c) / 64].insert(usize::from(c) % 64);
            }
        }
        if !discovered.contains(i) {
            self.new_visible |= visible;
            if let Some(k) = b.natural_wonder(plot) {
                self.wonders.insert(k.index());
            }
        }
    }
    pub(crate) fn finish(mut self, r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
        for plot in self.hazard_sites {
            w.discover_hazards(plot);
        }
        let mut count = 0;
        if let Some(c) = self.first_continent.take() {
            self.continents[usize::from(c) / 64].remove(usize::from(c) % 64);
            // The player's starting continent counts for boosts and the quest,
            // and prevents anyone else from claiming its world first.

            let mut first =
                !w.state().history().iter().any(|&(p, key)| {
                    p == actor && matches!(key, MomentKey::DiscoveredContinent(_))
                });
            for id in std::iter::once(c).chain(
                self.continents
                    .into_iter()
                    .enumerate()
                    .flat_map(|(i, bits)| bits.iter_ones().map(move |n| (i * 64 + n) as u8)),
            ) {
                let key = MomentKey::DiscoveredContinent(id);
                let world_first = !first && !w.state().history().iter().any(|&(_, k)| k == key);
                if !w.remember_moment(actor, key) {
                    continue;
                }
                count += 1;
                if !first {
                    if world_first {
                        record(r, w, actor, Moment::NewContinent);
                    }
                    if let Some(b) = &r.boosts {
                        crate::progression::boost_civic(r, w, actor, b.continent);
                    }
                }
                first = false;
            }
        }
        for i in self.wonders.iter_ones() {
            let wonder = NaturalWonderKind::new(i as u16);
            let key = MomentKey::DiscoveredWonder(wonder);
            if !w.state().history().contains(&(actor, key)) {
                gossip::notify(w, Gossip::Discovery(wonder), actor, None);
                record(r, w, actor, Moment::First(key));
                count += 1;
                if let Some(b) = &r.boosts {
                    crate::progression::boost_tech(r, w, actor, b.natural_wonder);
                }
                if w.state()
                    .has_city_state_bonus(actor, c6_rules::CityState::Kandy)
                {
                    crate::progression::works::relic(r, w, actor, UnitId::NONE);
                }
                if let Some(&(_, unit)) = self.witnesses.iter().find(|&&(k, _)| k == wonder) {
                    crate::progression::experience::recon(r, w, unit, 10);
                }
            }
        }
        super::quests::award(
            r,
            w,
            actor,
            c6_rules::Dedication::HicSuntDracones,
            3 * count,
        );
        if self.new_visible
            && !w
                .state()
                .history()
                .contains(&(actor, MomentKey::Circumnavigated))
        {
            let p = w.state().players().get(actor).unwrap();
            let width = usize::from(w.state().board().geometry().width());
            // XP2 checks every column on first visible reveal. A continuous
            // route or a wrapped map is not required.
            if (0..width).all(|x| {
                (x..p.discovered.len())
                    .step_by(width)
                    .any(|i| p.discovered.contains(i))
            }) {
                record(r, w, actor, Moment::First(MomentKey::Circumnavigated));
            }
        }
    }
}
