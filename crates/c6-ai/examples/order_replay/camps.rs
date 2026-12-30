//! Opening outposts for scripts/native/camps_replay.py.
use c6_rules::barbarians::RecruitTag;
use c6_sim::Simulator;
use c6_sim::state::PlayerKind;
use serde_json::json;

fn native_tag(tag: RecruitTag) -> &'static str {
    use RecruitTag::*;
    match tag {
        AntiCavalry => "CLASS_ANTI_CAVALRY",
        Recon => "CLASS_RECON",
        Melee => "CLASS_MELEE",
        Ranged => "CLASS_RANGED",
        MobileRanged => "CLASS_MOBILE_RANGED",
        LightCavalry => "CLASS_LIGHT_CAVALRY",
        HeavyCavalry => "CLASS_HEAVY_CAVALRY",
        HeavyChariot => "CLASS_HEAVY_CHARIOT",
        Siege => "CLASS_SIEGE",
        BatteringRam => "CLASS_BATTERING_RAM",
        NavalMelee => "CLASS_NAVAL_MELEE",
        NavalRanged => "CLASS_NAVAL_RANGED",
    }
}

pub(super) fn report(sim: &Simulator) {
    let state = sim.state();
    let tribes: Vec<_> = state
        .tribes()
        .iter()
        .map(|t| {
            let (interval, tags) = t.recruitment(state.game_speed());
            let needed: Vec<_> = tags
                .into_iter()
                .zip(t.needed)
                .flat_map(|(tag, count)| std::iter::repeat_n(native_tag(tag), usize::from(count)))
                .collect();
            let assault = t
                .muster
                .map(|m| m.assault)
                .or_else(|| t.expedition.as_ref().map(|e| e.assault));
            // The next seat's frame still has the last activation's handles.
            let last = state.turn().saturating_sub(1);
            json!({
                "plot": t.camp.index(),
                "name": t.name,
                "alive": t.alive,
                "boldness": t.boldness,
                "military_count": t.military_count,
                "military_turns": t.military_turns,
                "scouts": u8::from(t.scout.is_some()),
                "scout_turns": t.scout_turns,
                "interval": interval,
                "ranged_percent": t.name.ranged_percent(),
                "needed": needed,
                "scouting": !t.can_report(last),
                "attack": !t.can_launch(last),
                "assault": assault == Some(true),
            })
        })
        .collect();
    let (_, player) = state
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)
        .unwrap();
    let units: Vec<_> = player
        .units
        .iter()
        .map(|&id| {
            let u = state.units().get(id).unwrap();
            json!([
                sim.rules().unit(u.kind).key,
                u.plot.index(),
                u.hp,
                u.fortified_turns,
                u.movement.q8(),
                u.attacks_remaining,
                u.charges
            ])
        })
        .collect();
    println!(
        "C6_CAMPS {}",
        json!({"turn":state.turn(),"tribes":tribes,"units":units})
    );
}
