use super::*;
use c6_core::{TechKind, UnitKind};
use c6_sim::combat::strikes::Site as StrikeSite;
use c6_sim::{CultureOrder, DiplomacyOrder, RaidOrder, ReligionOrder};

#[test]
fn each_order_family_round_trips_through_both_command_formats() {
    let unit = UnitId::new(5);
    let city = CityId::new(2);
    let commands = [
        Command::Movement(MovementOrder::MoveVia {
            unit,
            via: vec![plot(1)],
            destination: plot(2),
        }),
        Command::Combat(CombatOrder::Strike(StrikeSite::City(city), unit)),
        Command::Unit(UnitOrder::FoundCity {
            settler: unit,
            name: "Troy".into(),
        }),
        Command::City(CityOrder::PurchasePlot {
            city,
            plot: plot(1),
        }),
        Command::Progression(ProgressionOrder::ChooseTech {
            tech: TechKind::Mining,
        }),
        Command::Religion(ReligionOrder::SpreadReligion { unit }),
        Command::Culture(CultureOrder::NameBand {
            unit,
            name: "Quartet".into(),
        }),
        Command::Diplomacy(DiplomacyOrder::Denounce { target: B }),
        Command::Raid(RaidOrder::DeliverScoutReport { scout: unit }),
        Command::EndTurn,
    ];
    let json = serde_json::to_value(&commands).unwrap();
    assert!(json[0]["Movement"]["MoveVia"].is_object());
    assert_eq!(
        serde_json::from_value::<Vec<Command>>(json).unwrap(),
        commands
    );
    let bytes = bincode::serialize(&commands).unwrap();
    assert_eq!(
        bincode::deserialize::<[Command; 10]>(&bytes).unwrap(),
        commands
    );
}

#[test]
fn recorded_orders_replay_from_checkpoint_with_identical_events_and_state() {
    let (mut live, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 12);
        (city, spawn(w, A, UnitKind::Warrior, 4))
    });
    let bytes = bincode::serialize(live.state()).unwrap();
    let mut replay = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
    let commands = vec![
        Command::Progression(ProgressionOrder::ChooseTech {
            tech: TechKind::Mining,
        }),
        Command::Progression(ProgressionOrder::ChooseCivic {
            civic: c6_core::CivicKind::CodeOfLaws,
        }),
        Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            city,
            item: c6_sim::state::ProductionItem::Unit(UnitKind::Warrior),
        }),
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(5) }),
        Command::EndTurn,
    ];
    let recording = serde_json::to_vec(&commands).unwrap();
    let decoded: Vec<Command> = serde_json::from_slice(&recording).unwrap();
    for (original, restored) in commands.into_iter().zip(decoded) {
        let expected = live.execute(A, original).unwrap();
        assert_eq!(replay.execute(A, restored).unwrap(), expected);
        assert_eq!(
            bincode::serialize(replay.state()).unwrap(),
            bincode::serialize(live.state()).unwrap()
        );
    }
}
