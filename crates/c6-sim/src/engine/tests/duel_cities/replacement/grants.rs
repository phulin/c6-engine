//! Retire Great People into a developed Chinese settlement. Branch the
//! same Duel save into wartime return, recapture and cultural replacement.
use super::*;
use crate::{
    GameEvent,
    diplomacy::{conquest, deals::Order, loyalty::Rebellion},
    lifecycle::ownership,
};
use c6_core::{DistrictId, DistrictKind};
use c6_rules::{
    Channel, DistrictRole, GreatPersonClass,
    great_people::{
        actions::{Effect, Legacy, Site},
        individuals,
    },
};
use c6_state::{
    diplomacy::{CitySettlement, WarCause},
    great_people::Past,
    intelligence::{Contact, Gossip},
    works::Venue,
};

pub(super) fn settlement() -> (GameState, CityId, Vec<PlotId>) {
    let (r, i) = stock_rules();
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_active_player(CHINA);
    w.set_met(ROME, CHINA);
    let home = w
        .state()
        .cities()
        .get(capital(w.state(), CHINA))
        .unwrap()
        .plot;
    let b = w.state().board();
    let g = b.geometry();
    let plot = g
        .neighborhood(home, 12)
        .find(|&p| {
            g.distance(p, home) >= 4
                && g.neighborhood(p, 1).count() == 7
                && g.neighborhood(p, 1).all(|q| {
                    b.is_passable_land(q)
                        && b.owner(q).is_none()
                        && b.natural_wonder(q).is_none()
                        && !b.has_goody(q)
                        && !b.has_camp(q)
                        && !w.state().units().iter().any(|(_, u)| u.plot == q)
                })
        })
        .unwrap();
    let ring = g.neighborhood(plot, 1).skip(1).collect();
    let settler = spawn_unit(r, &mut w, CHINA, i.settler, plot, None);
    lifecycle::can_found_city(r, w.state(), CHINA, settler).unwrap();
    let city = lifecycle::apply_found_city(r, i, &mut w, CHINA, settler, plot, String::new());
    w.edit_city(city, |c| c.population = 16);
    (s, city, ring)
}

fn build(w: &mut WorldMut<'_>, city: CityId, plot: PlotId, kind: DistrictKind) -> DistrictId {
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        stock_rules().0,
        w,
        &rt,
        city,
        ProductionItem::District { kind, plot },
    );
    w.state().board().district(plot).unwrap()
}

fn retire(s: GameState, plot: PlotId, grant: Effect) -> GameState {
    let mut state = s;
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = w.state().active_player();
    let r = stock_rules().0;
    let district = w.state().board().district(plot).unwrap();
    let role = r
        .district(w.state().districts().get(district).unwrap().kind)
        .role;
    let (person, def) = individuals()
        .find(|(_, d)| {
            d.action().is_some_and(|a| {
                a.effects.contains(&grant)
                    && (a.site == Site::District(role) || a.site == Site::Entertainment)
            })
        })
        .unwrap();
    let unit = spawn_unit(
        r,
        &mut w,
        actor,
        r.great_people_units[def.class as usize].unwrap(),
        plot,
        None,
    );
    // Stage the last retirement charge.
    w.edit_unit(unit, |u| u.charges = 1);
    let turn = w.state().turn();
    w.edit_great_people(|g| {
        g.past.push(Past {
            cost: 0,
            turn,
            person,
            recipient: Some((actor, unit)),
        })
    });
    let mut sim = ready(state);
    replay(
        &mut sim,
        Command::Unit(UnitOrder::ActivateGreatPerson { unit }),
    );
    assert!(sim.state().units().get(unit).is_none());
    sim.snapshot()
}

pub(super) fn assault(mut s: GameState, city: CityId, from: PlotId, owner: PlayerId) -> Simulator {
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_active_player(owner);
    w.edit_city(city, |c| c.hp = 1);
    let plot = w.state().cities().get(city).unwrap().plot;
    let attacker = spawn_unit(r, &mut w, owner, i.warrior, from, None);
    let mut sim = ready(s);
    let events = replay_events(&mut sim, attack(attacker, plot));
    assert!(
        events.iter().any(
            |e| matches!(e,GameEvent::CombatResolved{city_captured:Some(id),..} if *id == city)
        )
    );
    sim
}

#[test]
fn captured_industry_and_bank_survive_the_peace_but_retirements_follow_their_targets() {
    use Effect::*;
    let (r, i) = stock_rules();
    let (mut s, city, ring) = settlement();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let center = w.state().cities().get(city).unwrap().plot;
    let factory = build(&mut w, city, ring[0], i.industrial_zone);
    build(&mut w, city, ring[1], i.commercial_hub);
    let park = build(&mut w, city, ring[2], i.entertainment_complex);
    for (plot, effect) in [
        (center, HousingAmenities(4, 3)),
        (center, Appeal(2)),
        (center, ExtraDistrict),
        (ring[0], Retire(Legacy::FactoryProduction)),
        (ring[0], RegionalProduction),
        (ring[1], BankSlots),
        (ring[1], IncomingGold),
        (ring[2], RegionalEntertainment),
    ] {
        s = retire(s, plot, effect);
    }
    let mut w = s.world_mut(&mut log);
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(
        (
            c.engineers.housing,
            c.engineers.amenities,
            c.engineers.appeal,
            c.engineers.districts
        ),
        (4, 3, 2, 1)
    );
    assert_eq!(c.incoming_trade_bonuses, 1);
    assert_eq!(
        w.state()
            .districts()
            .get(factory)
            .unwrap()
            .extra_regional_production,
        2
    );
    assert_eq!(
        w.state()
            .districts()
            .get(park)
            .unwrap()
            .extra_regional_entertainment,
        1
    );
    let writer = individuals()
        .find(|(_, p)| p.class == GreatPersonClass::Writer)
        .unwrap()
        .0;
    let work = super::super::tourism::create(&mut w, ring[1], writer);
    assert_eq!(work.slot.venue, Venue::Building(i.bank));
    w.pillage_building(city, i.bank);
    w.begin_war(ROME, CHINA, WarCause::Formal);
    let mut sim = assault(s, city, ring[3], ROME);
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    assert_eq!(c.engineers, Default::default());
    assert_eq!(c.incoming_trade_bonuses, 0);
    assert_eq!(c.works, [work]);
    assert_eq!(works::slots(r, c, i.bank), 2);
    assert!(!c.has_operating_building(i.bank));
    assert!(c.has_operating_building(i.factory));
    assert_eq!(c.power_demand, 2);
    for id in [factory, park] {
        let d = s.districts().get(id).unwrap();
        assert_eq!(
            (
                d.extra_regional_range,
                d.extra_regional_production,
                d.extra_regional_entertainment
            ),
            (0, 0, 0)
        );
    }
    for actor in [ROME, CHINA] {
        assert_eq!(
            s.players()
                .get(actor)
                .unwrap()
                .gp_bonuses
                .contains(Legacy::FactoryProduction as usize),
            actor == CHINA
        );
    }
    assert!(
        replay_events(&mut sim, decide(city, CaptureDisposition::Keep)).contains(
            &GameEvent::CaptureResolved {
                city,
                disposition: CaptureDisposition::Keep,
                owner: Some(ROME)
            }
        )
    );

    // Advance the war clock and stage the repair, then return by treaty.
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    w.set_turn(15);
    economy::complete_item(
        r,
        &mut w,
        sim.runtime(),
        city,
        ProductionItem::RepairBuilding(i.bank),
    );
    let s = retire(s, center, HousingAmenities(2, 1));
    // A military return follows the same replacement rules.
    let recaptured = assault(s.clone(), city, ring[4], CHINA);
    let restored = recaptured.state().cities().get(city).unwrap();
    assert_eq!(restored.owner, CHINA);
    assert_eq!(restored.engineers, Default::default());
    assert_eq!(restored.works, [work]);
    assert!(recaptured.state().pending_capture().is_none());
    let mut sim = ready(s);
    let mut terms = conquest::peace_terms(sim.state(), ROME, CHINA).unwrap();
    let term = &mut terms.peace.as_mut().unwrap()[0];
    term.settlement = CitySettlement::Return;
    let term = *term;
    replay(&mut sim, Command::Deal(Order::Offer { to: CHINA, terms }));
    let mut state = sim.snapshot();
    state.world_mut(&mut log).set_active_player(CHINA);
    let mut sim = ready(state);
    assert!(
        replay_events(&mut sim, Command::Deal(Order::Accept { from: ROME })).contains(
            &GameEvent::CitySettled {
                term,
                former_owner: CHINA
            }
        )
    );
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.owner, CHINA);
    assert_eq!(c.engineers, Default::default());
    assert!(c.has_operating_building(i.bank));
    assert_eq!(c.works, [work]);
    assert_eq!(works::slots(r, c, i.bank), 2);
    assert_eq!(
        c.venues.iter().filter(|&&v| v == work.slot.venue).count(),
        1
    );
}

#[test]
fn district_grants_end_on_rebellion_and_the_original_owner_cannot_recover_them() {
    let (r, i) = stock_rules();
    let (mut s, city, ring) = settlement();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let holy = build(&mut w, city, ring[0], i.holy_site);
    let air = build(
        &mut w,
        city,
        ring[1],
        r.districts
            .iter()
            .find(|d| d.role == DistrictRole::Aerodrome)
            .unwrap()
            .kind,
    );
    let s = retire(s, ring[0], Effect::AdjacencyScience);
    let mut s = retire(s, ring[1], Effect::AirSlot);
    assert_eq!(s.great_people().holy_science, Some(holy));
    assert_eq!(s.great_people().extra_air_slot, Some(air));
    let mut w = s.world_mut(&mut log);
    w.edit_district(holy, |d| d.pillaged = true);
    let free = ownership::rebel(r, &mut w, city, Rebellion::Free).unwrap();
    assert_eq!(w.state().cities().get(city).unwrap().owner, free);
    assert_eq!(w.state().great_people().holy_science, None);
    assert_eq!(w.state().great_people().extra_air_slot, None);
    assert!(w.state().districts().get(holy).unwrap().pillaged);
    let from = ring
        .into_iter()
        .find(|&p| !w.state().units().iter().any(|(_, u)| u.plot == p))
        .unwrap();
    let mut sim = assault(s, city, from, ROME);
    replay(&mut sim, decide(city, CaptureDisposition::Liberate));
    let s = sim.state();
    assert_eq!(s.cities().get(city).unwrap().owner, CHINA);
    assert!(s.districts().get(holy).unwrap().pillaged);
    assert_eq!(s.great_people().holy_science, None);
    assert_eq!(s.great_people().extra_air_slot, None);
}

#[test]
fn first_power_is_local_to_each_rebuilt_city_and_never_copies_dispatched_fuel() {
    let (r, i) = stock_rules();
    let (mut state, city, ring) = settlement();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let hydro = r
        .buildings
        .iter()
        .find(|b| b.modifiers.iter().any(|m| m.channel == Channel::CityPower))
        .unwrap();
    build(&mut w, city, ring[0], hydro.district);
    economy::create_building(r, &mut w, city, hydro.kind);
    build(&mut w, city, ring[1], i.industrial_zone);
    economy::create_building(r, &mut w, city, i.workshop);
    economy::create_building(r, &mut w, city, i.factory);
    assert!(w.state().cities().get(city).unwrap().ever_generated_power);
    w.edit_city(city, |c| c.power_supplied = 2);
    w.edit_intelligence(|intel| {
        intel.record(
            CHINA,
            ROME,
            Contact {
                since: 1,
                level: 3,
                source: None,
                citizen: None,
            },
        )
    });
    for damaged in [false, true] {
        let mut s = state.clone();
        let mut w = s.world_mut(&mut log);
        if damaged {
            w.pillage_building(city, hydro.kind);
        }
        ownership::transfer(r, &mut w, city, ROME, 100);
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.temporary_power(), 0);
        assert_eq!(c.ever_generated_power, !damaged);
        assert_eq!(economy::power::fully_powered(r, w.state(), c), !damaged);
        if damaged {
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                &mut w,
                &rt,
                city,
                ProductionItem::RepairBuilding(hydro.kind),
            );
        }
        economy::power::settle(r, &mut w, ROME);
        assert_eq!(
            w.state()
                .intelligence()
                .pending
                .iter()
                .filter(|g| g.subject == ROME && g.kind == Gossip::Power(city))
                .count(),
            1
        );
        w.pillage_building(city, hydro.kind);
        ownership::transfer(r, &mut w, city, CHINA, 100);
        assert!(!w.state().cities().get(city).unwrap().ever_generated_power);
    }
}
