//! Import-only stub. See scripts/native/windows/replay.md.
#[path = "native_replay/import.rs"]
mod import;
#[path = "native_replay/opening.rs"]
mod opening;

use c6_core::{PlayerId, PlotId};
use import::{Frame, Template};
use serde_json::Value;
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

fn plot(v: &Value) -> PlotId {
    PlotId::new((v["x"].as_u64().unwrap() + 74 * v["y"].as_u64().unwrap()) as u32)
}

fn seat(raw: u32) -> PlayerId {
    PlayerId::new(match raw {
        63 => 15,
        62 => 16,
        0..=14 => raw,
        _ => unreachable!("checked seat"),
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let run = args
        .next()
        .ok_or("usage: native_replay RUN BOUNDARIES.jsonl")?;
    let mut index = BufReader::new(File::open(Path::new(&run).join("game.jsonl"))?).lines();
    let header: Value = serde_json::from_str(&index.next().ok_or("missing header")??)?;
    let start: Value = serde_json::from_str(&index.next().ok_or("missing opening")??)?;
    opening::validate(&header, &start)?;
    let mut saves =
        BufReader::new(File::open(args.next().ok_or("missing boundary stream")?)?).lines();
    let config: Value = serde_json::from_str(&saves.next().ok_or("missing save header")??)?;
    if config != header || !header["seed"].is_u64() {
        return Err("inconsistent scenario".into());
    }
    let template = Template::new(&header, &start);
    eprintln!("Unresolved in each import: {:?}", import::UNRESOLVED);
    let mut imported = 0;
    let mut failed = 0;
    let mut unknown = std::collections::BTreeSet::new();
    for (n, line) in saves.enumerate() {
        let result = serde_json::from_str::<Frame>(&line?)
            .map_err(|e| e.to_string())
            .and_then(|frame| {
                let snapshot = template.load(&frame)?;
                snapshot.check_import(&frame)?;
                Ok(snapshot)
            });
        match result {
            Ok(snapshot) => {
                imported += 1;
                unknown.extend(snapshot.unknown);
            }
            Err(error) => {
                failed += 1;
                eprintln!("seed {} save {n}: {error}", header["seed"]);
            }
        }
    }
    println!(
        "seed {} imported {imported}, failed {failed}, unknown definitions {unknown:?}",
        header["seed"]
    );
    println!("Import only. No actions replayed or successive saves compared.");
    if imported == 0 || failed > 0 {
        return Err("incomplete import".into());
    }
    Ok(())
}
