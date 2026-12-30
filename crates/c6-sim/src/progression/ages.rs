//! Era score is cumulative. Only points earned since the last world-era transition
//! count toward the next age.
pub(crate) mod exploration;
pub(crate) mod military;
pub(crate) mod ownership;
pub mod quests;
pub(crate) mod settlement;
use crate::WorldMut;
use crate::state::{MomentKey, Player, PlayerKind};
use c6_core::PlayerId;
use c6_rules::{Age, Dedication, Era};

#[derive(Clone, Copy, Debug)]
pub enum Recruitment {
    Free,
    Points,
    Gold { percent: u8 },
    Faith { percent: u8 },
}

#[derive(Clone, Copy, Debug)]
pub enum Moment {
    Village,
    Artifact {
        first: bool,
        world_first: bool,
    },
    Camp {
        plot: c6_core::PlotId,
    },
    WeaponsProgram,
    Wonder(Era),
    SettledNearRival,
    SettledHarshTerrain,
    SettledNewContinent,
    First(MomentKey),
    Railroad {
        plot: c6_core::PlotId,
        cities: [c6_core::CityId; 2],
    },
    Concert {
        unit: c6_core::UnitKind,
        plot: c6_core::PlotId,
    },
    NewContinent,
    MetMajor,
    MetEveryone {
        world_first: bool,
    },
    CasusBelli,
    LastCityTaken,
    Veteran,
    MasterSpy,
    DefeatedVeteran,
    DefeatedFormation,
    EmergencyMember,
    EmergencyTarget,
    DiplomaticVictoryResolution,
    ForeignCapital,
    AccessionKept,
    LevyCanceled,
    EnemySuzerainOusted,
    Levied {
        near_enemy: bool,
    },
    Pantheon,
    Religion,
    CompleteBeliefs {
        world_first: bool,
    },
    WartimeConversion,
    HolyCityConversion,
    GreatPerson {
        person: c6_rules::great_people::IndividualId,
        plot: c6_core::PlotId,
        method: Recruitment,
    },
    GovernmentTier(u8),
    GovernorAppointed,
    GovernorPromoted(c6_rules::GovernorKind),
    Park {
        world_first: bool,
    },
    Technology(Era),
    Civic(Era),
    Eureka,
    Inspiration,
    SpecialtyDistrict,
    Conversion,
    SpaceMilestone {
        world_first: bool,
    },
}

// TechCompleted and CivicCompleted use the owned items in the item's era,
// independently of the player's highest era. Count all players ever in the
// game, even non-majors and eliminated opponents, when checking world first.
fn research_score(
    state: &crate::state::GameState,
    actor: PlayerId,
    era: Era,
    items: impl Iterator<Item = usize>,
    known: fn(&Player) -> c6_core::BitMask128,
) -> u32 {
    if era <= state.start_era() {
        return 0;
    }
    let mut mask = c6_core::BitMask128::EMPTY;
    for index in items {
        mask.insert(index);
    }
    if (known(state.players().get(actor).unwrap()).0 & mask.0).count_ones() != 1 {
        return 0;
    }
    let world_first = !state
        .players()
        .iter()
        .any(|(id, p)| id != actor && known(p).0 & mask.0 != 0);
    1 + u32::from(world_first)
}

pub fn record(world: &mut WorldMut<'_>, actor: PlayerId, moment: Moment) {
    record_with_rules(c6_rules::stock_rules().0, world, actor, moment);
}

pub(crate) fn record_with_rules(
    rules: &c6_rules::CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    moment: Moment,
) {
    record_event(rules, world, actor, moment, None)
}

fn record_event(
    rules: &c6_rules::CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    moment: Moment,
    unit: Option<c6_core::UnitKind>,
) {
    let Some(p) = world.state().players().get(actor) else {
        return;
    };
    if p.kind != PlayerKind::Major {
        return;
    }
    // ObsoleteEra uses the configured start era. In the Neighborhood
    // pair only the world-first row has an obsolescence limit.
    let obsolete = match moment {
        Moment::Pantheon
        | Moment::GovernmentTier(1)
        | Moment::First(MomentKey::FirstSuzerain(_)) => Some(Era::Medieval),
        Moment::GovernmentTier(2) => Some(Era::Renaissance),
        Moment::GovernmentTier(4) => Some(Era::Future),
        Moment::EmergencyMember
        | Moment::GovernorPromoted(_)
        | Moment::First(
            MomentKey::CitySize(10)
            | MomentKey::Formation {
                rank: c6_rules::MilitaryFormation::Corps,
                naval: false,
                ..
            },
        ) => Some(Era::Modern),
        Moment::GovernmentTier(3)
        | Moment::First(MomentKey::Formation {
            rank: c6_rules::MilitaryFormation::Army,
            naval: false,
            ..
        }) => Some(Era::Atomic),
        Moment::First(MomentKey::Neighborhood)
            if !world
                .state()
                .history()
                .iter()
                .any(|&(_, k)| k == MomentKey::Neighborhood) =>
        {
            Some(Era::Modern)
        }
        _ => None,
    };
    if obsolete.is_some_and(|e| world.state().start_era() >= e) {
        return;
    }
    let quest = match moment {
        Moment::Eureka => Some(crate::state::EraQuest::Eureka),
        Moment::Inspiration => Some(crate::state::EraQuest::Inspiration),
        Moment::SpecialtyDistrict => Some(crate::state::EraQuest::SpecialtyDistrict),
        Moment::Conversion => Some(crate::state::EraQuest::Conversion),
        _ => None,
    };
    if let Some(source) = quest {
        return quests::award(rules, world, actor, source);
    }
    let mut recruitment = None;
    let mut debut = None;
    let mut government_first = None;
    let mut unit_first = None;
    let points = match moment {
        // ProjectCompletedMomentDispatcher awards exactly one moment per
        // launch. Only the four space missions have a world-first variant.
        Moment::SpaceMilestone { world_first: true } => 4,
        Moment::SpaceMilestone { world_first: false } | Moment::WeaponsProgram => 2,
        Moment::Artifact { first, world_first } => 1 + u32::from(first) + u32::from(world_first),
        Moment::Village if world.state().world_era() == Era::Ancient => 1,
        Moment::Camp { plot } => {
            let state = world.state();
            if state.world_era() > Era::Medieval {
                return;
            }
            let geometry = state.board().geometry();
            let nearby = p.cities.iter().any(|&id| {
                state
                    .cities()
                    .get(id)
                    .is_some_and(|city| geometry.distance(plot, city.plot) <= 6)
            });
            if nearby { 3 } else { 2 }
        }
        Moment::Park { world_first: true } => 4,
        Moment::Park { world_first: false } => 3,
        // Pantheon obsolescence depends on the configured start era.
        Moment::Pantheon
            if world
                .state()
                .players()
                .iter()
                .any(|(id, other)| id != actor && other.alive && other.pantheon.is_some()) =>
        {
            1
        }
        Moment::Pantheon => 2,
        Moment::WartimeConversion | Moment::CompleteBeliefs { world_first: false } => 3,
        Moment::HolyCityConversion | Moment::CompleteBeliefs { world_first: true } => 4,
        Moment::Religion if world.state().religions().len() == 1 => 3,
        Moment::Religion => 2,
        Moment::Wonder(era) => 3 + u32::from(era >= world.state().world_era()),
        Moment::SettledNearRival | Moment::SettledHarshTerrain => 1,
        Moment::SettledNewContinent => 2,
        Moment::NewContinent => 4,
        Moment::MetMajor => 1,
        Moment::MetEveryone { world_first } => {
            if world_first {
                5
            } else {
                3
            }
        }
        Moment::CasusBelli
        | Moment::AccessionKept
        | Moment::LevyCanceled
        | Moment::EnemySuzerainOusted => 2,
        Moment::LastCityTaken => 5,
        Moment::DiplomaticVictoryResolution => 2,
        Moment::EmergencyMember => 3,
        Moment::EmergencyTarget => 4,
        Moment::DefeatedFormation => 1,
        Moment::DefeatedVeteran => 3,
        Moment::Veteran => {
            // Both the first and subsequent level-five units earn one.
            world.remember_moment(actor, MomentKey::Veteran);
            1
        }
        Moment::MasterSpy => 1 + u32::from(world.remember_moment(actor, MomentKey::MasterSpy)),
        Moment::ForeignCapital => 4,
        Moment::Levied { near_enemy } => 1 + u32::from(near_enemy),
        Moment::Concert { unit, plot } => {
            let world_first = !world
                .state()
                .history()
                .iter()
                .any(|&(_, key)| key == MomentKey::TourismBomb);
            if !world.remember_moment(actor, MomentKey::TourismBomb) {
                return;
            }
            debut = Some((unit, plot, world_first));
            2 + u32::from(world_first)
        }
        Moment::Railroad { plot, cities } => {
            let Some(world_first) = world.remember_railroad(actor, plot, cities) else {
                return;
            };
            2 + u32::from(world_first)
        }
        Moment::First(key) => {
            let (personal, world_bonus) = match key {
                MomentKey::LargestByThreeCities
                | MomentKey::SettledNearWonder(_)
                | MomentKey::FullDistrict(_)
                | MomentKey::HighAdjacency(_) => (3, 0),
                MomentKey::SettledNearVolcano
                | MomentKey::SettledNearFloodplain
                | MomentKey::DisasterFertility => (1, 0),
                MomentKey::CitySize(_) => (1, 1),
                MomentKey::CoastalFloodPrevented | MomentKey::RiverFloodPrevented => (1, 0),
                MomentKey::Inquisition
                | MomentKey::StrategicUnit(_)
                | MomentKey::Formation { .. } => (1, 1),
                MomentKey::CommanderVictory(_) => (2, 0),
                MomentKey::ResourcePower | MomentKey::FirstShip => (2, 1),
                MomentKey::FirstAircraft => (3, 2),
                MomentKey::UniqueUnit(_)
                | MomentKey::UniqueBuilding(_)
                | MomentKey::UniqueDistrict(_)
                | MomentKey::UniqueImprovement(_) => (4, 0),
                MomentKey::Canal | MomentKey::ReturnedCity(_) => (2, 0),
                MomentKey::FirstSuzerain(_) => (0, 2),
                MomentKey::Corporation
                | MomentKey::Industry
                | MomentKey::LuxuryMonopoly
                | MomentKey::DiscoveredWonder(_) => (1, 2),
                MomentKey::ForeignPost(_) => (1, 0),
                MomentKey::Circumnavigated | MomentKey::PostInEveryEmpire => (3, 2),
                MomentKey::Neighborhood
                | MomentKey::RenewableEnergy
                | MomentKey::SeasideResort
                | MomentKey::MountainTunnel => (2, 1),
                _ => return,
            };
            // OnFindWonder consults the revealed features of ever-alive
            // majors only. Minor observers also remember the feature.
            let first = world_bonus != 0
                && !world.state().history().iter().any(|&(other, k)| {
                    k == key
                        && (!matches!(key, MomentKey::DiscoveredWonder(_))
                            || world
                                .state()
                                .players()
                                .get(other)
                                .is_some_and(|p| p.kind == PlayerKind::Major))
                });
            if !world.remember_moment(actor, key) {
                return;
            }
            unit_first = unit.map(|kind| (key, kind, first));
            personal + if first { world_bonus } else { 0 }
        }
        Moment::GreatPerson {
            person,
            plot,
            method,
        } => {
            use crate::state::great_people::RecruitmentKind as Kind;
            let Some(def) = person.definition() else {
                return;
            };
            // OnGreatPersonCreated tests patronage before comparing the
            // individual's era with the world era, even for older offers.
            let kind = match method {
                Recruitment::Faith { percent: 50.. } => Kind::Faith,
                Recruitment::Gold { percent: 50.. } => Kind::Gold,
                _ if def.era < world.state().world_era() => Kind::PastEra,
                _ => Kind::GameEra,
            };
            recruitment = Some((person, plot, kind));
            match kind {
                Kind::Gold | Kind::Faith => 3,
                Kind::GameEra | Kind::PastEra => 1,
            }
        }
        Moment::Technology(era) => research_score(
            world.state(),
            actor,
            era,
            rules
                .techs
                .iter()
                .filter(|t| t.era == era)
                .map(|t| t.kind.index()),
            |p| p.techs,
        ),
        Moment::Civic(era) => research_score(
            world.state(),
            actor,
            era,
            rules
                .civics
                .iter()
                .filter(|c| c.era == era)
                .map(|c| c.kind.index()),
            |p| p.civics,
        ),
        // ObsoleteEra filters by configured start era, never the current
        // world era. All four tiers and both governor moments allow Ancient starts.
        Moment::GovernmentTier(tier @ 1..=4) => {
            if p.government.is_none() || rules.government(p.government).tier != tier {
                return;
            }
            let key = MomentKey::GovernmentTier(tier);
            let first = !world.state().history().iter().any(|&(_, k)| k == key);
            if !world.remember_moment(actor, key) {
                return;
            }
            government_first = Some((tier, first));
            2 + u32::from(first)
        }
        Moment::GovernorAppointed => {
            if !c6_rules::GovernorKind::ALL
                .into_iter()
                .all(|g| p.has_governor(g))
                || !world.remember_moment(actor, MomentKey::AllGovernorsAppointed)
            {
                return;
            }
            1
        }
        Moment::GovernorPromoted(g) => {
            if c6_rules::GovernorPromotion::ALL
                .iter()
                .any(|t| t.governor() == g && p.governors.earned[g as usize] & t.bit() == 0)
                || !world.remember_moment(actor, MomentKey::GovernorFullyPromoted)
            {
                return;
            }
            1
        }
        _ => return,
    };
    // Quest points do not count toward the historical moment bonus.
    if points == 0 {
        return;
    }
    let bonus = if points >= 2 {
        crate::modifiers::sum_i32(
            rules,
            world.state(),
            c6_rules::TargetKind::Player,
            c6_rules::Channel::MomentScore,
            &crate::modifiers::EvalContext::for_player(actor),
        )
        .max(0) as u32
    } else {
        0
    };
    world.award_era_score(actor, points + bonus, None);
    if let Some((tier, first)) = government_first {
        world.record_government_moment(actor, tier, first, points + bonus);
    }
    if let Some((key, kind, first)) = unit_first {
        world.record_unit_moment(actor, key, kind, first, points + bonus);
    }
    if let Some((unit, plot, world_first)) = debut {
        // The moment takes its own copy of the venue name before the
        // operation removes a retiring band. Gossip retains the city ID.
        let state = world.state();
        let debut = crate::state::works::FirstConcert {
            turn: state.turn(),
            plot,
            unit,
            city_name: state
                .board()
                .city_owner(plot)
                .and_then(|id| state.cities().get(id))
                .map(|c| c.name.clone())
                .unwrap_or_default(),
            world_first,
            era_score: points + bonus,
        };
        world.player_mut(actor).unwrap().tourism_mut().first_concert = Some(debut);
    }
    if matches!(moment, Moment::Park { .. }) {
        world.edit_age(actor, |p| p.has_created_park = true);
    }
    if let Some((person, plot, kind)) = recruitment {
        let state = world.state();
        let item = crate::state::great_people::RecruitmentMoment {
            person,
            plot,
            kind,
            turn: state.turn(),
            world_era: state.world_era(),
            city_name: state.city_at_plot(plot).map(|(_, city)| city.name.clone()),
            era_score: points + bonus,
        };
        world.edit_great_people(|g| g.moments.push((actor, item)));
        quests::award(rules, world, actor, crate::state::EraQuest::GreatPerson);
    }
}

pub fn available(p: &Player, era: Era) -> impl Iterator<Item = Dedication> + '_ {
    Dedication::ALL.into_iter().filter(move |&d| {
        d.offered(era) && p.ages.dedication_choices > 0 && !p.ages.dedications.contains(d as usize)
    })
}

/// Standard-speed reference. Live matches use thresholds_at_speed.
pub fn thresholds(p: &Player) -> (u32, u32) {
    thresholds_at_speed(p, Default::default())
}

pub fn thresholds_at_speed(p: &Player, speed: c6_rules::GameSpeed) -> (u32, u32) {
    let shift = p.ages.era_start_shift + i32::from(p.ages.age_threshold_adjustment);
    let threshold = |base| {
        p.ages
            .era_start_score
            .saturating_add_signed(speed.slight(base) + shift)
    };
    (threshold(14), threshold(28))
}

// Check readiness ten turns before each potential end turn.
// Ages settle before Congress and before the first player's activation.
pub(crate) fn begin_round(
    rules: &c6_rules::CompiledRules,
    world: &mut WorldMut<'_>,
) -> Vec<(PlayerId, Age)> {
    let speed = world.state().game_speed();
    let min_duration = speed.adjust(40) as u32;
    let max_duration = speed.adjust(60) as u32;
    const COUNTDOWN: u32 = 10;

    let state = world.state();
    let era = state.world_era();
    let next = match era {
        Era::Ancient => Era::Classical,
        Era::Classical => Era::Medieval,
        Era::Medieval => Era::Renaissance,
        Era::Renaissance => Era::Industrial,
        Era::Industrial => Era::Modern,
        Era::Modern => Era::Atomic,
        Era::Atomic => Era::Information,
        Era::Information => Era::Future,
        Era::Future => return Vec::new(),
    };
    let turn = state.turn();
    if let Some(end) = state.era_transition_turn() {
        return if turn >= end {
            advance_with_rules(rules, world, next)
        } else {
            Vec::new()
        };
    }

    let elapsed = turn.saturating_sub(state.era_start_turn());
    if elapsed < min_duration - COUNTDOWN {
        return Vec::new();
    }
    let mut ahead = 0;
    let mut total = 0;
    for (_, player) in state.players().iter() {
        if player.alive && player.kind == PlayerKind::Major {
            total += 1;
            ahead += i32::from(player.era > era);
        }
    }
    if 2 * ahead >= total || elapsed >= max_duration - COUNTDOWN {
        world.schedule_era_transition(turn + COUNTDOWN);
    }
    Vec::new()
}

pub fn advance(world: &mut WorldMut<'_>, era: Era) -> Vec<(PlayerId, Age)> {
    advance_with_rules(c6_rules::stock_rules().0, world, era)
}

fn advance_with_rules(
    rules: &c6_rules::CompiledRules,
    world: &mut WorldMut<'_>,
    era: Era,
) -> Vec<(PlayerId, Age)> {
    if era <= world.state().world_era() {
        return Vec::new();
    }
    // XP2 snapshots all player slots before expiring dedications or firing
    // golden age grants. Only living majors receive a new threshold.
    for index in 0..world.state().players().slot_count() {
        let id = PlayerId::new(index as u32);
        if world
            .state()
            .players()
            .get(id)
            .is_some_and(|p| p.kind == PlayerKind::Major)
        {
            world.edit_age(id, |a| {
                a.previous_scores = [a.scores(), a.previous_scores[0]]
            });
        }
    }
    let ages: Vec<_> = world
        .state()
        .players()
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        .map(|(id, p)| {
            let (normal, golden) = thresholds_at_speed(p, world.state().game_speed());
            let age = if p.ages.era_score < normal {
                Age::Dark
            } else if p.ages.era_score < golden {
                Age::Normal
            } else if p.ages.age == Age::Dark {
                Age::Heroic
            } else {
                Age::Golden
            };
            (id, age)
        })
        .collect();
    let options = Dedication::ALL
        .into_iter()
        .filter(|d| d.offered(era))
        .count() as u8;
    for &(id, age) in &ages {
        super::government::expire_dedications(rules, world, id);
        let cities = world.state().players().get(id).unwrap().cities.len();
        world.edit_age(id, |p| {
            // All other per-era shifts (government, amenities and research)
            // are zero in stock XP2 beyond the initial Ancient adjustment.
            p.era_start_shift = cities.saturating_sub(1) as i32;
            p.age = age;
            p.era_start_score = p.previous_scores[0].total;
            p.age_threshold_adjustment += match age {
                Age::Dark => -5,
                Age::Golden | Age::Heroic => 5,
                Age::Normal => 0,
            };
            p.dedications = Default::default();
            p.dedication_choices = options.min(if age == Age::Heroic { 3 } else { 1 });
        });
    }
    // Golden callbacks see the new age and no previous dedications.
    // The world-era change itself follows all personal transitions.
    for &(id, age) in &ages {
        if age.is_golden() {
            crate::traits::golden_age(rules, world, id);
        }
    }
    crate::economy::trade::extend_routes(world, era);
    world.set_world_era(era);
    crate::diplomacy::quests::refresh(rules, world);
    ages
}

/// XP2's TeamVictorious listener ends ages only in the last world era.
/// Outstanding choices and cumulative scores are independent of active bonuses.
pub(crate) fn on_victory(rules: &c6_rules::CompiledRules, world: &mut WorldMut<'_>) {
    for index in 0..world.state().players().slot_count() {
        let id = PlayerId::new(index as u32);
        if world
            .state()
            .players()
            .get(id)
            .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        {
            super::government::expire_dedications(rules, world, id);
            world.edit_age(id, |p| {
                p.dedications = Default::default();
                p.age = Age::Normal;
            });
        }
    }
}
