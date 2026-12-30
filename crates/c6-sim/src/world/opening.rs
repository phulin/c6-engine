//! Era-specific starting units and balances. Each player resolves their own
//! handicap before the first unit is initialized.
use super::{CityStateSelection, MapOptions, landscape, spawn_unit};
use crate::WorldMut;
use crate::state::{GameState, Player, PlayerKind};
use crate::{economy::construction, movement, visibility::units::Source};
use c6_core::GovernmentKind;
use c6_core::{BitSet, CityId, DistrictKind, EntityId, PlayerId, PlotId, TeamId, UnitId, UnitKind};
use c6_rules::{CityState, CompiledRules, Difficulty, Era, GameSpeed, Leader};

/// A missing handicap inherits the game value, including for human seats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SeatDifficulty {
    pub human: bool,
    pub difficulty: Option<Difficulty>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StockSetup<'a> {
    pub leaders: &'a [Leader],
    /// Enable Barbarian Clans mode, including candidate city-state seats.
    pub barbarian_clans: bool,
    pub minors: CityStateSelection<'a>,
    pub options: MapOptions,
    pub teams: Option<&'a [TeamId]>,
    pub speed: GameSpeed,
    /// Ancient through Information. Unconfigured eras fall back to Ancient.
    pub start_era: Era,
    /// Count MatchConfig.turn_limit from the start turn instead of using
    /// the normal absolute GameSpeed deadline. A zero cap disables both.
    pub custom_turn_limit: bool,
    pub victories: crate::state::VictoryOptions,
    pub difficulty: Difficulty,
    /// Player order, majors then city-states. Missing entries are computer
    /// seats at the game difficulty. City-states are always computer seats.
    pub seats: &'a [SeatDifficulty],
}

// XP2 chooses from the full weighted pool and retries exclusions up to
// four times. The fifth rejection enters the RandomAgendas fallback:
// the first candidate (City State Protector) has Agendas index 2, whose
// RandomAgendas row is also City State Protector. Both histories allow it.
fn draw_agenda(
    history: c6_rules::HistoricalAgenda,
    mut pick: impl FnMut(usize) -> usize,
) -> c6_rules::OpeningAgenda {
    use c6_rules::OpeningAgenda;
    let pool = OpeningAgenda::ANCIENT;
    for _ in 0..5 {
        let agenda = pool[pick(pool.len())];
        if agenda.allowed(history) {
            return agenda;
        }
    }
    OpeningAgenda::CityStateProtector
}

pub(super) fn participants(
    w: &mut WorldMut<'_>,
    setup: StockSetup<'_>,
    majors: u8,
    minors: &[CityState],
    starts: &[PlotId],
) {
    let r = w.rules();
    let era = w.state().start_era();
    let opening = era.opening();
    let rows = &r.starts[era as usize];
    let count = w.state().board().plot_count();
    let mut area_ids = vec![0; count];
    for (id, area) in landscape::areas(w.state().board()).into_iter().enumerate() {
        for plot in area {
            area_ids[plot] = id;
        }
    }
    let majors = usize::from(majors);
    let mut seen = BitSet::new(count);
    let mut discoveries = Vec::new();
    for index in 0..majors + minors.len() {
        let (kind, name, minor) = if index < majors {
            (PlayerKind::Major, format!("Player {}", index + 1), None)
        } else {
            let identity = minors[index - majors];
            (
                PlayerKind::CityState,
                identity.name().to_owned(),
                Some(identity),
            )
        };
        let seat = setup.seats.get(index).copied().unwrap_or_default();
        let difficulty = seat.difficulty.unwrap_or(setup.difficulty);
        let human = seat.human && minor.is_none();
        let mut player = Player::new(
            PlayerId::NONE,
            name,
            kind,
            count,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            // StartingGovernments.Change requests a review, not an adoption.
            if era >= Era::Medieval {
                GovernmentKind::NONE
            } else {
                GovernmentKind::Chiefdom
            },
        );
        player.city_state = minor;
        if player.government.is_some() {
            player.government_changed_on = Some(w.state().turn());
        }
        player.gold = i64::from(setup.speed.adjust(opening.gold)) * 100;
        player.faith = i64::from(setup.speed.adjust(opening.faith)) * 100;
        player.highest_melee_strength = opening.melee[usize::from(minor.is_some())];
        player.highest_ranged_strength = opening.ranged;
        if minor.is_none() {
            player.diplomatic_victory_points = opening.victory_points;
        }
        player.current_civic = (era == Era::Ancient).then_some(c6_core::CivicKind::CodeOfLaws);
        player.policy_unlocked_this_turn = era != Era::Ancient;
        player.start_plot = starts.get(index).copied().and_then(PlotId::into_option);
        let (grants, units) = rows.units(era, difficulty, human, minor.is_some());
        player.founding_grants = grants;
        let range = if minor.is_some() { 1 } else { 2 };
        let start = player.start_plot;
        let leader = if minor.is_some() {
            None
        } else {
            r.leader(setup.leaders.get(index).copied())
        };
        if era == Era::Ancient
            && let Some(history) = leader.and_then(|d| d.leader.historical_agenda())
        {
            player.opening_agenda =
                Some(draw_agenda(history, |len| w.gameplay_rng().draw_index(len)));
        }
        let owner = w.add_player(player);
        w.edit_player_facts(owner, |facts| facts.era = era);
        if human {
            w.edit_player(owner, |player| {
                player.set_human_difficulty(Some(difficulty))
            });
        } else {
            w.edit_player(owner, |player| {
                player.set_computer_difficulty(Some(difficulty))
            });
        }
        if let Some(def) = leader {
            crate::traits::initialize(w, owner, def);
        }
        for &civic in &rows.civics {
            crate::progression::boost_civic(w, owner, civic);
        }
        for &tech in &rows.techs {
            crate::progression::boost_tech(w, owner, tech);
        }
        previous_research(w, owner);
        let Some(start) = start else { continue };
        seen.clear();
        let mut first = true;
        // Initialize at the center before resolving same-class conflicts.
        // A failed alternate search leaves the new unit on the start tile.
        for (base, count, forced) in units {
            if count == 0 {
                continue;
            }
            let kind = if minor.is_some() {
                base
            } else {
                available(r, w.state().players().get(owner).unwrap(), base)
            };
            for _ in 0..count {
                let id = spawn_unit(w, owner, kind, start, None);
                // Player::Units::Create raises OnUnitCreated even without
                // a producing city, before alternate placement. Record the
                // resolved starting type just like a later trained copy.
                crate::progression::ages::military::created(w, owner, kind);
                if w.state().board().terrain(start).is_water() {
                    w.edit_unit(id, |u| u.embarked = true);
                }
                reveal(r, w.state(), id, &mut seen, &mut discoveries);
                let conflict = !first
                    && (forced
                        || (!r.unit(kind).flags.is_trader
                            && w.state().units().iter().any(|(other, u)| {
                                if other == id || u.plot != start {
                                    return false;
                                }
                                let (a, b) = (r.unit(kind), r.unit(u.kind));
                                a.layer_mask() == b.layer_mask()
                                    && (u.owner != owner
                                        || (a.formation == b.formation && a.domain == b.domain))
                            })));
                first = false;
                if conflict {
                    let s = w.state();
                    let u = s.units().get(id).unwrap();
                    if let Some(to) = movement::placement::search(
                        r,
                        s,
                        u,
                        range,
                        &seen,
                        |p| area_ids[p.index()] == area_ids[start.index()],
                        |p| p == start,
                    ) {
                        movement::placement::relocate(w, id, to);
                        {
                            reveal(r, w.state(), id, &mut seen, &mut discoveries);
                        }
                    }
                }
                let mp = movement::max_movement(r, w.state(), id);
                w.edit_unit(id, |u| {
                    u.movement = mp;
                    u.movement_start = mp;
                });
            }
        }
    }
    // Replay placements in unit order after both historical and random
    // agendas. Reserve names for every major before the first discovery.
    for (actor, plot) in discoveries {
        super::geography::discover(w, actor, plot);
    }
}

// The setup pass needs revealed tiles before SimRuntime publishes visibility.
// Reuse the same unit footprint, including elevation and obscuring features.
fn reveal(
    r: &CompiledRules,
    s: &GameState,
    id: UnitId,
    seen: &mut BitSet,
    discoveries: &mut Vec<(PlayerId, PlotId)>,
) {
    let u = s.units().get(id).unwrap();
    let names = s.board().has_territory_map()
        && s.players().get(u.owner).unwrap().kind == PlayerKind::Major;
    Source::resolve(r, s, u).visit(r, s.board(), s.districts(), |i, _| {
        if seen.insert(i) && names {
            discoveries.push((u.owner, PlotId::from_index(i)));
        }
    });
}

pub(crate) fn founding(w: &mut WorldMut<'_>, owner: PlayerId, city: CityId) {
    let r = w.rules();
    let p = w.state().players().get(owner).unwrap();
    let mut grants = p.founding_grants;
    if grants != Default::default() {
        let rows = &r.starts[w.state().start_era() as usize];
        for kind in rows.spend(&mut grants).into_iter().flatten() {
            construction::grant_founding(w, city, kind);
        }
        w.edit_player(owner, |player| player.founding_grants = grants);
    }
    if w.state().players().get(owner).is_some_and(|p| {
        p.kind == PlayerKind::CityState && p.difficulty().is_some_and(|d| d.ancient_minor().1)
    }) {
        // Minor walls ignore the prerequisite technology.
        if crate::economy::defenses::player_capacity(r, w.state(), owner) == 0 {
            construction::create_building(w, city, c6_core::BuildingKind::AncientWalls);
        }
    }
    starting_buildings(w, city, DistrictKind::CityCenter);
}

pub(crate) fn starting_buildings(w: &mut WorldMut<'_>, city: CityId, district: DistrictKind) {
    let r = w.rules();
    let era = w.state().start_era();
    if era == Era::Ancient {
        return;
    }
    let owner = w.state().cities().get(city).unwrap().owner;
    let leader = r.leader(w.state().players().get(owner).unwrap().leader);
    for rows in r.starts.iter().take(era as usize + 1) {
        for &base in &rows.buildings {
            let required = r.building(base).district;
            if leader.map_or(required, |l| l.district(required)) != district {
                continue;
            }
            let k = leader.map_or(base, |l| l.building(base));
            if construction::can_produce(
                r,
                w.state(),
                city,
                crate::state::ProductionItem::Building(k),
            )
            .is_ok()
            {
                construction::create_building(w, city, k);
            }
        }
    }
}

fn available(r: &CompiledRules, p: &Player, mut kind: UnitKind) -> UnitKind {
    let leader = r.leader(p.leader);
    let resolve = |k| leader.map_or(k, |l| l.unit(k));
    for _ in 0..r.units.len() {
        let Some(next) = r.unit(kind).upgrade_to else {
            break;
        };
        let next = resolve(next);
        let d = r.unit(next);
        if next == kind
            || d.prereq_tech.is_some_and(|k| !p.has_tech(k))
            || d.prereq_civic.is_some_and(|k| !p.has_civic(k))
        {
            break;
        }
        kind = next;
    }
    resolve(kind)
}

/// Set previous-era flags and activate their persistent civic modifiers.
/// This is not ordinary research completion and awards no era moments.
pub(crate) fn previous_research(w: &mut WorldMut<'_>, owner: PlayerId) {
    let r = w.rules();
    let era = w.state().start_era();
    if era == Era::Ancient {
        return;
    }
    let mut agenda = false;
    w.edit_player_facts(owner, |facts| {
        facts.era = era;
        for d in &r.techs {
            if d.era < era {
                facts.techs.insert(d.kind.index());
            }
        }
    });
    for d in &r.civics {
        if d.era < era
            && w.edit_player_facts(owner, |facts| facts.civics.insert(d.kind.index()))
            && matches!(
                w.players().get(owner).unwrap().kind,
                PlayerKind::Major | PlayerKind::CityState
            )
        {
            w.edit_player(owner, |p| {
                agenda |= d.grants_random_agenda;
                p.trade_capacity = p.trade_capacity.saturating_add(d.trade_routes);
                p.set_governor_titles(p.governor_titles.saturating_add(d.governor_titles));
                p.set_envoys_available(p.envoys_available.saturating_add(u16::from(d.envoy_grant)));
            });
        }
    }
    if agenda {
        crate::diplomacy::agendas::nationalism(w, owner);
    }
}

#[cfg(test)]
mod tests;
