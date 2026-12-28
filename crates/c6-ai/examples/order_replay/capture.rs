use c6_core::StockRng;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, PartialEq)]
pub struct Order {
    pub half: usize,
    pub owner: u32,
    pub kind: String,
    pub name: String,
    pub actor: i64,
    pub origin: [i32; 2],
    pub target: [i32; 2],
    pub actual: [i32; 2],
    pub before: usize,
    pub after: usize,
}
#[derive(Deserialize)]
struct Draw {
    sequence: usize,
    stream: usize,
    bound: u32,
    result: u32,
    before: [u32; 5],
    after: [u32; 5],
}

pub struct Capture {
    pub orders: Vec<Order>,
    pub counts: Vec<(usize, usize)>,
    pub boundaries: Vec<usize>,
    pub stream: Vec<StockRng>,
    pub draws: Vec<(u32, u32)>,
}

impl Capture {
    pub fn check_prefix(&self, control: &Self, round: usize) -> Result<(), String> {
        let halves = 2 * round;
        if round == 0 || control.boundaries.len() != halves || halves > self.boundaries.len() {
            return Err(format!("expected checkpoint for round {round}"));
        }
        let end = self.orders.partition_point(|o| o.half < halves);
        if self.orders[..end] != control.orders {
            let seq = self.orders[..end]
                .iter()
                .zip(&control.orders)
                .take_while(|(a, b)| a == b)
                .count();
            return Err(format!(
                "round {round} order or RNG marker mismatch at seq={seq}"
            ));
        }
        if self.boundaries[..halves] != control.boundaries
            || self.draws[..self.boundaries[halves - 1]] != control.draws
        {
            return Err(format!("round {round} RNG prefix mismatch"));
        }
        if self.counts[..halves] != control.counts {
            return Err(format!("round {round} roster count mismatch"));
        }
        Ok(())
    }
}

pub fn read(path: std::ffi::OsString) -> Capture {
    let r: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(r["fixture_success"], true, "native fixture failed");
    let setup = &r["configuration"]["new_game_fixture"]["scenario"];
    let expected = json!({"ruleset":"RULESET_EXPANSION_2","mode":"HOTSEAT","map_script":"Pangaea.lua","map_size":"MAPSIZE_DUEL","era":"ERA_ANCIENT","speed":"GAMESPEED_STANDARD","handicap":"DIFFICULTY_PRINCE","start_turn":0,"sync_seed":1,"map_seed":1,"city_states":2});
    for (key, value) in expected.as_object().unwrap() {
        assert_eq!(&setup[key], value, "unsupported {key}");
    }
    for key in [
        "world_age",
        "temperature",
        "rainfall",
        "sea_level",
        "resources",
        "start",
    ] {
        assert_eq!(setup["map_parameters"][key], 2, "unsupported {key}");
    }
    let seats = setup["slots"].as_array().unwrap();
    assert_eq!(seats.len(), 2);
    for (index, leader) in ["LEADER_TRAJAN", "LEADER_QIN"].iter().enumerate() {
        assert_eq!(seats[index]["owner"], index);
        assert_eq!(seats[index]["team"], index);
        assert_eq!(seats[index]["status"], 3);
        assert_eq!(seats[index]["leader"], *leader);
    }
    parse(r["stderr"].as_str().unwrap())
}

fn parse(log: &str) -> Capture {
    let mut orders: Vec<Order> = Vec::new();
    let mut counts = Vec::new();
    let mut ranges = Vec::new();
    let mut boundaries = Vec::new();
    let mut rng = StockRng::from_seed(1);
    let mut stream = vec![rng];
    let mut draws = Vec::new();
    let mut complete = false;
    let mut half = 0;
    for line in log.lines() {
        if let Some(row) = line.strip_prefix("C6_RNG_TRACE ") {
            assert!(!complete);
            if row.starts_with("complete ") {
                assert_eq!(row, format!("complete calls {} streams 1", draws.len()));
                complete = true;
                continue;
            }
            let d: Draw = serde_json::from_str(row).unwrap();
            assert_eq!(d.sequence, draws.len());
            assert_eq!(d.stream, 0);
            let state = |r: StockRng| [r.seed(), r.call_count(), 0, 0, 1];
            assert_eq!(d.before, state(rng));
            assert_eq!(d.result, rng.below(d.bound));
            assert_eq!(d.after, state(rng));
            stream.push(rng);
            draws.push((d.bound, d.result));
        } else if let Some(row) = line.strip_prefix("C6_ARENA half ") {
            let fields = row.split_whitespace().collect::<Vec<_>>();
            let i = counts.len();
            let n = |j: usize| fields[j].parse::<usize>().unwrap();
            assert_eq!(
                (n(0), n(2), n(6), n(8)),
                (i, i % 2, i + 1, 0),
                "incomplete native half"
            );
            assert_eq!(
                n(4),
                orders
                    .iter()
                    .filter(|o| o.half == i && o.kind == "unit")
                    .count(),
                "missing unit orders"
            );
            counts.push((n(10), n(12)));
        } else if let Some(row) = line.strip_prefix("C6_DUEL_ORDER ") {
            let f: Vec<_> = row.split_whitespace().collect();
            assert_eq!(f.len(), 12, "{row}");
            let n = |i: usize| f[i].parse::<usize>().unwrap();
            assert_eq!(n(0), orders.len(), "order sequence");
            assert_eq!(n(1), half, "unexpected half");
            assert_eq!(n(2), half % 2, "unexpected owner");
            let xy = |i: usize| [f[i].parse().unwrap(), f[i + 1].parse().unwrap()];
            orders.push(Order {
                half,
                owner: n(2) as u32,
                kind: f[3].into(),
                name: f[4].into(),
                actor: f[5].parse().unwrap(),
                origin: xy(6),
                target: xy(8),
                actual: xy(10),
                before: 0,
                after: 0,
            });
            if f[3] == "end_turn" {
                half += 1;
            }
        } else if let Some(row) = line.strip_prefix("C6_DUEL_RNG ") {
            let [seq, before, after] = numbers(row);
            assert_eq!(seq, ranges.len());
            ranges.push((before, after));
        } else if let Some(row) = line.strip_prefix("C6_DUEL_BOUNDARY ") {
            let [index, count] = numbers(row);
            assert_eq!(index, boundaries.len());
            boundaries.push(count);
        }
    }
    assert!(complete, "missing --trace-opening");
    assert!(
        half > 0 && half % 2 == 0,
        "expected complete rounds from --trace-orders"
    );
    assert_eq!(boundaries.len(), half);
    assert_eq!(counts.len(), half);
    assert_eq!(ranges.len(), orders.len());
    let mut last = 0;
    for (o, (before, after)) in orders.iter_mut().zip(ranges) {
        assert!(
            last <= before
                && before <= after
                && after <= boundaries[o.half]
                && boundaries[o.half] < stream.len(),
            "inconsistent RNG markers {o:?}"
        );
        o.before = before;
        o.after = after;
        last = if o.kind == "end_turn" {
            boundaries[o.half]
        } else {
            after
        };
    }
    assert_eq!(orders.last().unwrap().kind, "end_turn");
    assert_eq!(last, draws.len(), "unaccounted trailing draws");
    Capture {
        orders,
        boundaries,
        stream,
        draws,
        counts,
    }
}

fn numbers<const N: usize>(row: &str) -> [usize; N] {
    row.split_whitespace()
        .map(|s| s.parse().unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn round() -> String {
        let mut log = String::from("C6_RNG_TRACE complete calls 0 streams 1\n");
        for i in 0..2 {
            log += &format!(
                "C6_DUEL_ORDER {i} {i} {i} end_turn end_turn -1 -1 -1 -1 -1 -1 -1\nC6_DUEL_RNG {i} 0 0\nC6_DUEL_BOUNDARY {i} 0\nC6_ARENA half {i} owner {i} unit_actions 0 completed {} status 0 units 4 cities 0\n",
                i + 1
            );
        }
        log
    }
    #[test]
    fn checks_whole_prefix_including_order_ranges_and_draw_bounds() {
        let mut full = parse(&round());
        let mut short = parse(&round());
        full.boundaries.extend([0, 0]);
        assert!(full.check_prefix(&short, 1).is_ok());
        assert!(full.check_prefix(&short, 2).is_err());
        short.orders[1].before = 1;
        assert!(full.check_prefix(&short, 1).is_err());
        short.orders[1].before = 0;
        full.boundaries[1] = 1;
        short.boundaries[1] = 1;
        full.draws.push((2, 0));
        short.draws.push((3, 0));
        assert!(full.check_prefix(&short, 1).is_err());
        short.draws[0] = (2, 0);
        short.orders.remove(0);
        assert!(full.check_prefix(&short, 1).is_err());
    }

    #[test]
    fn reads_round() {
        assert_eq!(parse(&round()).counts, [(4, 0); 2]);
    }
    #[test]
    #[should_panic(expected = "order sequence")]
    fn rejects_repeated_order() {
        parse(&round().replace("ORDER 1", "ORDER 0"));
    }
    #[test]
    #[should_panic(expected = "missing unit orders")]
    fn rejects_omitted_action() {
        parse(&round().replace("unit_actions 0", "unit_actions 1"));
    }
    #[test]
    #[should_panic(expected = "inconsistent RNG markers")]
    fn rejects_unobserved_draw() {
        parse(&round().replace("BOUNDARY 1 0", "BOUNDARY 1 1"));
    }
}
