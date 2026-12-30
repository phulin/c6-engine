//! The archive saves turn endpoints and first hits. Infer the intermediate
//! steps only if these constrain the legal movement sequence uniquely.
use super::*;
use crate::disasters::{footprint, resume_with_wind, start_weather_at, wind_options};
use crate::state::Board;
use c6_core::Direction;
use c6_rules::weather::{STORMS, Weather};

struct Track<'a> {
    board: &'a Board,
    event: Weather,
    endpoints: &'a [PlotId],
    affected: &'a [PlotId],
}

impl Track<'_> {
    // One extra direction per turn is drawn before the budget check.
    // Its precise value is unknowable if multiple choices would stop.
    fn search(
        &self,
        from: PlotId,
        budget: u8,
        hits: usize,
        path: &mut Vec<(Direction, bool)>,
        result: &mut Option<Vec<(Direction, bool)>>,
    ) {
        let mut seen = 0;
        let mut stopped = false;
        'wind: for (dir, _) in wind_options(self.board, from, false) {
            // West occurs twice at the equator.
            if seen & dir.bit() != 0 {
                continue;
            }
            seen |= dir.bit();
            let next = self.board.geometry().neighbor(from, dir).unwrap();
            let cost = if self.event.terrain(self.board.terrain(next)) {
                1
            } else {
                2
            };
            if cost > budget {
                if stopped || from != self.endpoints[0] {
                    continue;
                }
                stopped = true;
                path.push((dir, false));
                if self.endpoints.len() > 1 {
                    Self {
                        endpoints: &self.endpoints[1..],
                        ..*self
                    }
                    .search(from, 8, hits, path, result);
                } else if hits == self.affected.len() {
                    assert!(result.replace(path.clone()).is_none(), "ambiguous track");
                }
                path.pop();
                continue;
            }
            let mut n = hits;
            for p in footprint(self.board, next, self.event.hexes) {
                if self.affected[..n].contains(&p) {
                    continue;
                }
                if self.affected.get(n) != Some(&p) {
                    continue 'wind;
                }
                n += 1;
            }
            path.push((dir, true));
            self.search(next, budget - cost, n, path, result);
            path.pop();
        }
    }
}

#[test]
#[ignore = "requires the prepared 228 pair with storm records"]
fn gotm_228_storm_tracks_and_first_hits() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let mut state = opening(&d, Leader::BullMoose);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let mut events = Vec::new();
    let mut tracks = Vec::new();
    let rows = d["climate"]["storms"].as_array().unwrap();
    let plots = |v: &Value| {
        v.as_array()
            .unwrap()
            .iter()
            .map(|p| PlotId::new(num(p)))
            .collect::<Vec<_>>()
    };
    for row in rows {
        let centers = plots(&row["centers"]);
        let affected = plots(&row["affected"]);
        let source = match row["source"].as_str().unwrap() {
            "dust" => Source::Dust,
            "hurricane" => Source::Hurricane,
            "blizzard" => Source::Blizzard,
            _ => unreachable!(),
        };
        let severity = if row["severity"] == 1 {
            Severity::Major
        } else {
            Severity::Extreme
        };
        let event = STORMS
            .into_iter()
            .find(|e| e.source == source && e.severity == severity)
            .unwrap();
        let mut result = None;
        Track {
            board: w.state().board(),
            event,
            endpoints: &centers[1..],
            affected: &affected,
        }
        .search(centers[0], 8, 0, &mut vec![], &mut result);
        tracks.push((
            event,
            centers,
            affected,
            result.expect("no legal storm track").into_iter(),
        ));
    }
    assert_eq!(tracks.len(), 17);
    super::fertility::first_events(&d, &mut w);
    // Synthetic damage and fertility stream. Wind steps are supplied below.
    *w.gameplay_rng() = c6_core::StockRng::from_seed(3335);
    for turn in 16..=186 {
        w.set_turn(turn);
        events.clear();
        let mut active = w
            .state()
            .climate()
            .disasters
            .storms
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.active.then_some(i))
            .collect::<Vec<_>>()
            .into_iter();
        let mut current = active.next();
        let mut steps = Vec::new();
        let mut expected = Vec::new();
        resume_with_wind(&mut w, |w, p, preview| {
            let i = current.unwrap();
            let dir = if preview {
                current = active.next();
                expected.push(GameEvent::StormMoved {
                    storm: i,
                    steps: std::mem::take(&mut steps),
                    endpoint: p,
                });
                if turn == num(&rows[i]["turn"]) + 2 {
                    Direction::ALL[num(&rows[i]["direction"]) as usize]
                } else {
                    wind_options(w.state().board(), p, true).next().unwrap().0
                }
            } else {
                let (dir, moved) = tracks[i].3.next().unwrap();
                if moved {
                    steps.push(w.state().board().geometry().neighbor(p, dir).unwrap());
                }
                dir
            };
            assert!(wind_options(w.state().board(), p, preview).any(|(d, _)| d == dir));
            Some(dir)
        });
        events.extend(w.runtime_mut().take_events());
        assert!(current.is_none());
        for movement in expected {
            assert!(events.contains(&movement));
        }
        if turn == 18 {
            // The dust storm finishes before the new blizzard forms.
            let ds = &w.state().climate().disasters;
            let event = &ds.history[ds.storms[0].history];
            assert_eq!(event.fertility_added, rows[0]["gains"]);
            super::fertility::check_prefix(&d, &w, 16);
        }
        for (i, _) in rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row["turn"] == turn)
        {
            start_weather_at(&mut w, tracks[i].0, tracks[i].1[0]);
            events.extend(w.runtime_mut().take_events());
        }
        let ds = &w.state().climate().disasters;
        for (i, s) in ds.storms.iter().enumerate() {
            let record = &ds.history[s.history];
            let age = (turn - record.turn) as usize;
            assert_eq!(s.turn_end_plots, tracks[i].1[..=age.min(2)]);
            assert_eq!(s.active, age < 2);
            if age >= 2 {
                assert_eq!(s.affected, tracks[i].2);
                assert_eq!(record.direction.unwrap() as u32, num(&rows[i]["direction"]));
                assert_eq!(record.population_lost, rows[i]["pop"]);
                assert_eq!(record.units_lost, rows[i]["units"]);
                if rows[i]["tiles"] == 0 {
                    assert_eq!(record.tiles_damaged, 0);
                }
            }
        }
    }
    assert!(tracks.iter_mut().all(|t| t.3.next().is_none()));
    assert_eq!(tracks.iter().map(|t| t.2.len()).sum::<usize>(), 485);
}
