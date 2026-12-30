//! Branches from the seeded Duel with exact XP2 signal and reward checks.
use super::*;
use crate::progression::{self, boosts};
use crate::state::{income::TICK, reports::ResearchCompletion};
use c6_core::{BuildingKind, CivicKind, DistrictKind, ImprovementKind, UnitKind};
use c6_core::{PlotId, ResourceKind, TechKind};
use c6_rules::{
    Dedication, Era,
    boosts::Reward::{self, *},
};

fn ring(s: &GameState, owner: PlayerId) -> Vec<PlotId> {
    let c = s.cities().get(capital(s, owner)).unwrap();
    c.territory
        .iter()
        .copied()
        .filter(|&p| p != c.plot)
        .collect()
}

fn awards(context: &crate::SimRuntime, owner: PlayerId) -> Vec<Reward> {
    context
        .events()
        .iter()
        .filter_map(|d| match *d {
            crate::GameEvent::ResearchBoosted { player, reward, .. } if player == owner => {
                Some(reward)
            }
            _ => None,
        })
        .collect()
}

fn price(s: &GameState, tech: TechKind) -> i64 {
    let t = stock_rules().tech(tech);
    i64::from(progression::scaled_research_cost(
        t.cost,
        t.era,
        s.world_era(),
    )) * 64
}

#[test]
fn third_mine_dispatches_craftsmanship_wheel_iron_and_apprenticeship_in_order() {
    for owner in [ROME, CHINA] {
        let mut s = duel();
        let sites = ring(&s, owner);
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        for &p in &sites[..2] {
            w.set_resource(p, ResourceKind::NONE);
            w.set_improvement(p, ImprovementKind::Mine);
            progression::constructed_improvement(&mut w, p);
        }
        let plot = sites[2];
        w.set_resource(plot, ResourceKind::Iron);
        w.set_improvement(plot, ImprovementKind::Mine);
        w.player_mut(owner)
            .unwrap()
            .insert_tech(TechKind::BronzeWorking);
        assert!(awards(&context, owner).is_empty());
        let mut hidden = s.clone();
        let mut w = s.world_mut(&mut context);
        progression::constructed_improvement(&mut w, plot);
        boosts::improvement(&mut w, plot, false);
        assert_eq!(
            awards(&context, owner),
            [
                Inspiration(CivicKind::Craftsmanship),
                Eureka(TechKind::Wheel),
                Eureka(TechKind::IronWorking),
                Eureka(TechKind::Apprenticeship)
            ]
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = hidden.world_mut(&mut context);
        w.set_improvement_pillaged(sites[0], true);
        w.set_improvement_pillaged(plot, true);
        boosts::resource_revealed(&mut w, owner, ResourceKind::Iron, plot);
        w.set_improvement_pillaged(plot, false);
        boosts::improvement(&mut w, plot, false);
        w.set_improvement_pillaged(sites[0], false);
        boosts::improvement(&mut w, sites[0], false);
        assert_eq!(
            awards(&context, owner),
            [Eureka(TechKind::Wheel), Eureka(TechKind::Apprenticeship)]
        );
    }
}

#[test]
fn delayed_archer_counts_for_machinery_but_not_mercenaries() {
    let r = stock_rules();
    let mercenaries = r
        .civics
        .iter()
        .find(|c| c.key == "mercenaries")
        .unwrap()
        .kind;
    for owner in [ROME, CHINA] {
        let mut s = duel();
        let mut context = crate::SimRuntime::setup();
        let plots = ring(&s, owner);
        let mut w = s.world_mut(&mut context);
        let mut spawn = |kind, plot| {
            let id = spawn_unit(&mut w, owner, kind, plot, None);
            progression::unit_created(&mut w, id);
            id
        };
        for &plot in &plots[..4] {
            spawn(UnitKind::Warrior, plot);
        }
        let gone = spawn(UnitKind::Archer, plots[4]);
        spawn(UnitKind::Archer, plots[5]);
        assert!(awards(&context, owner).is_empty());
        let mut branch = s.clone();
        let center = s.cities().get(capital(&s, owner)).unwrap().plot;
        let mut w = s.world_mut(&mut context);
        let id = spawn_unit(&mut w, owner, UnitKind::Archer, center, None);
        progression::unit_created(&mut w, id);
        assert_eq!(
            awards(&context, owner),
            [Inspiration(mercenaries), Eureka(TechKind::Machinery)]
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = branch.world_mut(&mut context);
        lifecycle::destroy_unit(&mut w, gone);
        let mut swept = w.state().clone();
        let id = spawn_unit(&mut w, owner, UnitKind::Archer, center, None);
        progression::unit_created(&mut w, id);
        assert_eq!(awards(&context, owner), [Eureka(TechKind::Machinery)]);

        let mut context = crate::SimRuntime::setup();
        let mut w = swept.world_mut(&mut context);
        let mut pass = w.state().players().get(owner).unwrap().unit_turn_end();
        while pass.next_instance(w.state()).is_some() {}
        w.finish_unit_turn(pass);
        let id = spawn_unit(&mut w, owner, UnitKind::Archer, center, None);
        progression::unit_created(&mut w, id);
        assert!(awards(&context, owner).is_empty());
    }
}

#[test]
fn copied_markets_report_banking_before_guilds_without_qin_rolls() {
    let r = stock_rules();
    let guilds = r.civics.iter().find(|c| c.key == "guilds").unwrap();
    let banking = r.techs.iter().find(|t| t.key == "banking").unwrap().kind;
    let wonder = r.wonders.iter().find(|w| w.key == "ruhr_valley").unwrap();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let acquired = capital(&s, ROME);
    let sites = ring(&s, ROME);
    for owner in [ROME, CHINA] {
        let city = capital(&s, owner);
        let plot = ring(&s, owner)[0];
        let mut w = s.world_mut(&mut context);
        economy::complete_item(
            &mut w,
            city,
            ProductionItem::District {
                kind: DistrictKind::CommercialHub,
                plot,
            },
        );
        economy::complete_item(&mut w, city, ProductionItem::Building(BuildingKind::Market));
        assert!(
            !w.state()
                .players()
                .get(owner)
                .unwrap()
                .civic_boosts
                .contains(guilds.kind.index())
        );
    }
    let bank_cost = price(&s, banking);
    let guild_cost = i64::from(progression::scaled_research_cost(
        guilds.cost,
        guilds.era,
        s.world_era(),
    )) * 64;
    let mut w = s.world_mut(&mut context);
    w.pillage_building(acquired, BuildingKind::Market);
    w.add_city_building(acquired, BuildingKind::WaterMill);
    w.add_city_building(acquired, BuildingKind::AncientWalls);
    w.complete_wonder(wonder.kind, acquired, sites[1]);
    let mut p = w.player_mut(CHINA).unwrap();
    p.set_current_civic(Some(guilds.kind));
    p.set_current_tech(Some(banking));
    p.set_civic_progress_precise(guilds.kind.index(), guild_cost - TICK);
    p.set_tech_progress_precise(banking.index(), bank_cost - TICK);
    p.set_culture_overflow_precise(3 * TICK);
    p.set_science_overflow_precise(5 * TICK);
    let lifetime = p.lifetime_culture_precise();
    let mut replay: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    for state in [&mut s, &mut replay] {
        let mut context = crate::SimRuntime::setup();
        let rng = state.rng().gameplay;
        let mut w = state.world_mut(&mut context);
        lifecycle::ownership::transfer(&mut w, acquired, CHINA, 100);
        assert_eq!(w.state().rng().gameplay, rng);
        assert_eq!(
            w.runtime_mut().take_events().into_iter().filter_map(|e| match e {
 crate::GameEvent::TechCompleted{player,tech} => Some(crate::state::reports::ResearchCompletion::Technology{player,tech}),
 crate::GameEvent::CivicCompleted{player,civic} => Some(crate::state::reports::ResearchCompletion::Civic{player,civic}),
 _=>None,
 }).collect::<Vec<_>>(),
            [
                ResearchCompletion::Technology {
                    player: CHINA,
                    tech: banking
                },
                ResearchCompletion::Civic {
                    player: CHINA,
                    civic: guilds.kind
                },
            ]
        );
        let p = w.state().players().get(CHINA).unwrap();
        assert_eq!((p.current_civic, p.current_tech), (None, None));
        // Drama and Poetry costs 132, awarding Qin 64 before the last Guilds tick.
        assert_eq!(p.civic_progress[CivicKind::DramaAndPoetry.index()], 6400);
        assert_eq!(p.lifetime_culture_precise(), lifetime + 6400 * 64 + TICK);
        assert_eq!(
            (p.culture_overflow_precise(), p.science_overflow_precise()),
            (3 * TICK, 5 * TICK)
        );
        boosts::restored(&mut w, acquired);
        assert_eq!(
            awards(&context, CHINA),
            [
                Inspiration(CivicKind::DramaAndPoetry),
                Eureka(TechKind::Engineering),
                Eureka(TechKind::Construction),
                Inspiration(guilds.kind),
                Eureka(banking),
                Eureka(TechKind::Flight),
                Eureka(r.boosts.as_ref().unwrap().classical_wonder)
            ]
        );
    }
    assert!(s == replay);
}

#[test]
fn qin_rolls_the_civic_pool_after_a_wonder_eureka_completes_construction() {
    let r = stock_rules();
    for owner in [ROME, CHINA] {
        let mut s = duel();
        let mut context = crate::SimRuntime::setup();
        let cost = price(&s, TechKind::Construction);
        let mut rng = s.rng().gameplay;
        let mut w = s.world_mut(&mut context);
        let mut p = w.player_mut(owner).unwrap();
        for d in &r.techs {
            if d.era == Era::Classical && d.has_boost && d.kind != TechKind::Construction {
                p.tech_boosts_mut().insert(d.kind.index());
            }
        }
        for d in &r.civics {
            if d.era == Era::Classical
                && d.has_boost
                && ![CivicKind::GamesAndRecreation, CivicKind::MilitaryTraining].contains(&d.kind)
            {
                p.civic_boosts_mut().insert(d.kind.index());
            }
        }
        p.set_current_tech(Some(TechKind::Construction));
        p.set_tech_progress_precise(TechKind::Construction.index(), cost - TICK);
        let before = p.ages.era_score;
        w.edit_age(owner, |a| {
            a.dedications.insert(Dedication::FreeInquiry as usize);
        });
        boosts::wonder(&mut w, owner, Era::Classical);
        let mut expected = vec![];
        if owner == CHINA {
            rng.draw_index(1);
            rng.draw_index(1);
            expected.extend([
                Eureka(TechKind::Construction),
                Inspiration(CivicKind::GamesAndRecreation),
                Inspiration(CivicKind::MilitaryTraining),
            ]);
        }
        expected.push(Eureka(r.boosts.as_ref().unwrap().classical_wonder));
        assert_eq!(w.state().rng().gameplay, rng);
        assert_eq!(awards(&context, owner), expected);
        let mut events = Vec::new();
        let mut w = s.world_mut(&mut context);
        events.extend(w.runtime_mut().take_events());
        let boosts: Vec<_> = events
            .iter()
            .filter_map(|e| match *e {
                crate::GameEvent::ResearchBoosted {
                    player,
                    reward,
                    progress_before,
                } => {
                    assert_eq!(player, owner);
                    let prior = if reward == Eureka(TechKind::Construction) {
                        (cost / (256 * TICK) - 1) as i32
                    } else {
                        0
                    };
                    assert_eq!(progress_before, prior);
                    Some(reward)
                }
                _ => None,
            })
            .collect();
        assert_eq!(boosts, expected);
        if owner == CHINA {
            assert!(
                matches!(events.first(),Some(crate::GameEvent::ResearchBoosted {reward:Eureka(t),..}) if *t == TechKind::Construction)
            );
            assert!(events.iter().any(
                |e| matches!(e,crate::GameEvent::TechCompleted{tech,..} if *tech==TechKind::Construction)
            ));
        }
        let count = events.len();
        events.extend(w.runtime_mut().take_events());
        assert_eq!(events.len(), count);
        let p = s.players().get(owner).unwrap();
        assert_eq!(p.has_tech(TechKind::Construction), owner == CHINA);
        assert_eq!(
            p.ages.era_score - before,
            if owner == CHINA { 4 } else { 1 }
        );
    }
}

#[test]
fn meeting_both_minor_seats_then_the_other_major_grants_writing_once_each() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for owner in [ROME, CHINA] {
        for id in [2, 3] {
            boosts::met(&mut w, owner, PlayerId::new(id));
        }
        let p = w.state().players().get(owner).unwrap();
        assert!(
            !p.civic_boosts
                .contains(CivicKind::PoliticalPhilosophy.index())
        );
        assert!(!p.tech_boosts.contains(TechKind::Writing.index()));
    }
    boosts::met(&mut w, ROME, CHINA);
    boosts::met(&mut w, CHINA, ROME);
    for (owner, amount) in [(ROME, 1900), (CHINA, 2400)] {
        assert_eq!(
            w.state().players().get(owner).unwrap().tech_progress[TechKind::Writing.index()],
            amount
        );
    }
    for owner in [ROME, CHINA] {
        assert_eq!(awards(&context, owner), [Eureka(TechKind::Writing)]);
    }
}

#[test]
fn captured_districts_arrive_individually_and_skip_unfinished_sites() {
    let mut s = duel();
    let acquired = capital(&s, CHINA);
    let plots = ring(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = w.state().cities().get(acquired).unwrap().districts[0];
    let mut d = *w.state().districts().get(center).unwrap();
    for (index, kind) in [
        DistrictKind::Encampment,
        DistrictKind::Campus,
        DistrictKind::TheaterSquare,
        DistrictKind::HolySite,
    ]
    .into_iter()
    .enumerate()
    {
        d.kind = kind;
        d.plot = plots[index];
        d.pillaged = index == 1;
        d.completed = index != 3;
        w.insert_district(d);
    }
    w.add_city_building(acquired, BuildingKind::Library);
    w.edit_age(ROME, |a| {
        a.dedications.insert(Dedication::FreeInquiry as usize);
    });
    lifecycle::ownership::transfer(&mut w, acquired, ROME, 100);
    assert!(w.state().board().district(plots[3]).is_none());
    assert_eq!(
        awards(&context, ROME),
        [
            Inspiration(CivicKind::StateWorkforce),
            Inspiration(CivicKind::MilitaryTraining),
            Eureka(TechKind::Mathematics)
        ]
    );
    assert_eq!(
        context
            .events()
            .iter()
            .filter(|d| matches!(
                d,
                crate::GameEvent::EraScoreAwarded {
                    player: ROME,
                    dedication: Some(Dedication::FreeInquiry),
                    ..
                }
            ))
            .count(),
        2
    );
}

#[test]
fn city_state_discoveries_boost_research_without_claiming_major_world_firsts() {
    use c6_core::EntityId;
    use progression::ages::exploration::Discoveries;
    let mut s = duel();
    let minor = PlayerId::new(2);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let wonder = (0..w.state().board().plot_count())
        .find(|&i| {
            w.state()
                .board()
                .natural_wonder(PlotId::from_index(i))
                .is_some()
                && [minor, ROME]
                    .iter()
                    .all(|&p| !w.state().players().get(p).unwrap().discovered.contains(i))
        })
        .unwrap();
    w.set_continent(PlotId::from_index(wonder), 250);
    for (actor, points) in [(minor, 0), (ROME, 7)] {
        let before = w.state().players().get(actor).unwrap().ages.era_score;
        for visible in [false, true, true] {
            let p = w.state().players().get(actor).unwrap();
            let mut seen = Discoveries::start(w.state(), actor).unwrap();
            seen.visit(&p.discovered, w.state().board(), wonder, visible);
            seen.finish(&mut w, actor);
            let p = w.state().players().get(actor).unwrap();
            assert!(p.tech_boosts.contains(TechKind::Astrology.index()));
            assert_eq!(
                p.civic_boosts.contains(CivicKind::ForeignTrade.index()),
                visible
            );
        }
        assert_eq!(
            w.state().players().get(actor).unwrap().ages.era_score - before,
            points
        );
    }
    assert_eq!(
        awards(&context, minor),
        [
            Eureka(TechKind::Astrology),
            Inspiration(CivicKind::ForeignTrade)
        ]
    );
}

#[test]
fn natural_wonder_and_second_continent_credit_the_actual_observer() {
    use progression::ages::exploration::Discoveries;
    let mut s = duel();
    for owner in [ROME, CHINA] {
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let p = w.state().players().get(owner).unwrap();
        let b = w.state().board();
        let mut seen = Discoveries::start(w.state(), owner).unwrap();
        for index in 0..b.plot_count() {
            seen.visit(&p.discovered, b, index, true);
        }
        let continents = (0..b.plot_count())
            .filter_map(|n| {
                let c = b.continent(PlotId::new(n as u32));
                (c != 0).then_some(c)
            })
            .collect::<std::collections::HashSet<_>>();
        assert!((0..b.plot_count()).any(|n| b.natural_wonder(PlotId::new(n as u32)).is_some()));
        seen.finish(&mut w, owner);
        let p = w.state().players().get(owner).unwrap();
        assert!(p.tech_boosts.contains(TechKind::Astrology.index()));
        assert_eq!(
            p.civic_boosts.contains(CivicKind::ForeignTrade.index()),
            continents.len() > 1
        );
        assert!(
            awards(&context, owner)
                .iter()
                .filter(|&&k| k == Eureka(TechKind::Astrology))
                .count()
                <= 1
        );
    }
}

#[test]
fn third_barbarian_uses_the_killers_position_in_the_boost_table() {
    let r = stock_rules();
    let tactics = r
        .techs
        .iter()
        .find(|d| d.key == "military_tactics")
        .unwrap()
        .kind;
    for (owner, kind, expected) in [
        (
            ROME,
            UnitKind::Slinger,
            [Eureka(TechKind::Archery), Eureka(TechKind::BronzeWorking)],
        ),
        (
            CHINA,
            UnitKind::Spearman,
            [Eureka(TechKind::BronzeWorking), Eureka(tactics)],
        ),
    ] {
        let mut s = duel();
        let barbarians = s
            .players()
            .iter()
            .find(|(_, p)| p.kind == crate::state::PlayerKind::Barbarian)
            .unwrap()
            .0;
        let plots = ring(&s, owner);
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let warrior = spawn_unit(&mut w, owner, UnitKind::Warrior, plots[0], None);
        let specialist = spawn_unit(&mut w, owner, kind, plots[1], None);
        for (n, winner) in [warrior, warrior, specialist, specialist]
            .into_iter()
            .enumerate()
        {
            let victim = spawn_unit(&mut w, barbarians, UnitKind::Warrior, plots[2], None);
            boosts::kill(&mut w, owner, Some(winner), Some(victim), true);
            lifecycle::destroy_unit(&mut w, victim);
            let p = w.state().players().get(owner).unwrap();
            assert_eq!(p.barbarians_killed as usize, n + 1);
            assert_eq!(
                p.tech_boosts.contains(TechKind::BronzeWorking.index()),
                n >= 2
            );
        }
        assert_eq!(awards(&context, owner), expected);
    }
}

#[test]
fn oxford_drawing_flight_prevents_the_industrial_wonder_eureka() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let plot = ring(&s, ROME)[0];
    let kind = r
        .wonders
        .iter()
        .find(|d| d.key == "oxford_university")
        .unwrap()
        .kind;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for t in r.techs.iter().filter(|t| t.kind != TechKind::Flight) {
        w.player_mut(ROME).unwrap().insert_tech(t.kind);
    }
    crate::economy::complete_item(
        &mut w,
        city,
        crate::state::ProductionItem::Wonder { kind, plot },
    );
    let p = w.state().players().get(ROME).unwrap();
    assert!(p.has_tech(TechKind::Flight));
    assert!(!p.tech_boosts.contains(TechKind::Flight.index()));
    assert!(!awards(&context, ROME).contains(&Eureka(TechKind::Flight)));
}

#[test]
fn delayed_ironclad_counts_for_steel_only_until_the_unit_sweep() {
    let r = stock_rules();
    let steel = r.techs.iter().find(|t| t.key == "steel").unwrap().kind;
    let mut s = duel();
    let plot = ring(&s, ROME)[0];
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let ship = spawn_unit(&mut w, ROME, UnitKind::Ironclad, plot, None);
    w.edit_unit_grants(ship, |g| g.ignore_resource_maintenance = true);
    w.delay_unit_death(ship).unwrap();
    for swept in [false, true] {
        let mut branch = s.clone();
        let mut context = crate::SimRuntime::setup();
        let mut w = branch.world_mut(&mut context);
        if swept {
            let mut pass = w.state().players().get(ROME).unwrap().unit_turn_end();
            while pass.next_instance(w.state()).is_some() {}
            w.finish_unit_turn(pass);
        }
        w.set_resource(plot, ResourceKind::Coal);
        w.set_improvement(plot, ImprovementKind::Mine);
        boosts::improvement(&mut w, plot, true);
        assert_eq!(awards(&context, ROME).contains(&Eureka(steel)), !swept);
    }
}
