use super::*;
use c6_core::DistrictId;
use c6_rules::great_people::individuals;
use c6_sim::progression::works::Order;
use c6_sim::state::{great_people::Past, works::Work};

pub(crate) fn venue(w: &mut WorldMut<'_>, city: CityId, x: u32, key: &str) -> BuildingKind {
    let r = stock_rules();
    let b = r.buildings.iter().find(|b| b.key == key).unwrap();
    w.insert_district(c6_sim::state::District {
        id: DistrictId::NONE,
        city,
        kind: b.district,
        plot: plot(x),
        construction_cost: 120,
        suspended_progress: 0,
        suspended_fraction: 0,
        repair_air_slots: 0,
        extra_regional_range: 0,
        extra_regional_production: 0,
        extra_regional_entertainment: 0,
        strikes_remaining: 0,
        last_damage_turn: None,
        completed: true,
        pillaged: false,
        hp: 100,
        max_hp: 100,
        outer_hp: 0,
        outer_max_hp: 0,
    });
    w.add_city_building(city, b.kind);
    b.kind
}

pub(crate) fn creator(w: &mut WorldMut<'_>, x: u32, name: &str) -> UnitId {
    let (id, d) = individuals().find(|(_, d)| d.key == name).unwrap();
    let kind = stock_rules().great_people_units[d.class as usize].unwrap();
    let unit = spawn(w, A, kind, x);
    w.set_unit_charges(unit, d.action_charges);
    let turn = w.state().turn();
    w.record_great_person_past(Past {
        cost: 0,
        person: id,
        turn,
        recipient: Some((A, unit)),
    });
    unit
}

pub(crate) fn create(s: &mut Simulator, creator: UnitId) -> Work {
    let work = PlayerView::from_simulator(s, A)
        .unwrap()
        .creatable_work(creator)
        .unwrap();
    assert!(
        PlayerView::from_simulator(s, B)
            .unwrap()
            .creatable_work(creator)
            .is_none()
    );
    s.execute(
        A,
        Command::GreatWork(Order::Create {
            creator,
            slot: work.slot,
        }),
    )
    .unwrap();

    assert!(
        s.state()
            .cities()
            .get(work.slot.city)
            .unwrap()
            .works
            .contains(&work)
    );
    work
}

pub(crate) fn advance(s: &Simulator, turn: u32, edit: impl FnOnce(&mut WorldMut<'_>)) -> Simulator {
    let mut state = s.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(turn);
    edit(&mut w);
    c6_sim::visibility::refresh_all(&mut w);
    let state = bincode::deserialize(&bincode::serialize(&state).unwrap()).unwrap();
    Simulator::from_snapshot(state)
}
