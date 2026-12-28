//! Target era in archaeological records is the defender's personal era.
use super::*;
use crate::{progression::archaeology, world::barbarians};
use c6_rules::Era;
use c6_state::archaeology::Source;

#[test]
#[ignore = "requires the GOTM 222 pair and moments"]
fn gotm_222_barbarian_battle_eras() {
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let moments = read("C6_GOTM_222_MOMENTS");
    let mut s = opening(&pair, Leader::Shaka);
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let barb = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Barbarian,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    assert_eq!(barb.index(), 6);
    let mut counts = [0; 6];
    let mut zulu = 0;
    let mut rows = moments.as_array().unwrap().iter().peekable();
    for turn in 1..=211 {
        w.set_turn(turn);
        // Supply combat locations and the attackers' reported eras.
        // All six majors play before seat 63.
        while let Some(m) = rows.next_if(|m| m["turn"] == turn) {
            let water = m["kind"] == "MOMENT_SHIP_SUNK";
            if !water && m["kind"] != "MOMENT_BATTLE_FOUGHT" {
                continue;
            }
            let data = |key: u32| {
                num(&m["extra"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|x| x[0] == key)
                    .unwrap()[1])
            };
            if data(2801681860) != 63 {
                continue;
            }
            let actor = PlayerId::new(num(&m["seat"]));
            let plot = PlotId::new(num(&m["x"]) + 74 * num(&m["y"]));
            let era = r
                .techs
                .iter()
                .find(|d| d.era as u32 == data(1306798379))
                .unwrap()
                .era;
            w.player_mut(actor).unwrap().set_era(era);
            archaeology::battle(&mut w, actor, barb, plot, water);
            let record = w.state().archaeology().moments.last().unwrap();
            assert_eq!(record.source == Source::Shipwreck, water);
            let (id, target) = record.opponent.unwrap();
            assert_eq!(id, barb);
            assert_eq!(target as u32, data(1453187739), "T{turn}");
            counts[target as usize] += 1;
            if actor.index() == 0 {
                zulu += 1;
            }
        }
        // At each transition supply three of six majors with a common
        // discovery. Neither its identity nor its actual providers are known.
        let next = match turn {
            71 => Some(Era::Medieval),
            105 => Some(Era::Renaissance),
            130 => Some(Era::Industrial),
            170 => Some(Era::Modern),
            _ => None,
        };
        if let Some(era) = next {
            for seat in 1..=3 {
                let mut p = w.player_mut(PlayerId::new(seat)).unwrap();
                if era == Era::Medieval {
                    p.insert_civic(r.civics.iter().find(|d| d.era == era).unwrap().kind);
                } else {
                    p.insert_tech(r.techs.iter().find(|d| d.era == era).unwrap().kind);
                }
            }
        }
        barbarians::activate_research(r, &mut w, barb);
        if turn == 1 {
            let p = w.state().players().get(barb).unwrap();
            assert!(p.has_tech(i.shipbuilding));
            assert_eq!(p.era, Era::Ancient);
        }
    }
    assert_eq!(counts, [0, 103, 112, 74, 103, 120]);
    assert_eq!(zulu, 85);
}
