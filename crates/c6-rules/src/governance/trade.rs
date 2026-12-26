//! Policy and government effects on trade. TradeToDestination is supplied by
//! the sender, so its condition is evaluated against the sender's diplomacy.
use crate::{
    Channel::*, Era, ModifierDef, ModifierOp::*, Predicate::*, ResourceClass, RuleFlag,
    TargetKind::*, UnitClass as Class,
};
use c6_core::Yields;

pub(super) fn effects(key: &str) -> Vec<ModifierDef> {
    let effect = |target, channel, predicate, op| ModifierDef {
        target,
        channel,
        predicate,
        op,
    };
    let sent = |p, y| effect(City, TradeSent, p, AddYields(y));
    let domestic = |food, production| {
        sent(
            FriendlyTerritory,
            Yields::whole(food, production, 0, 0, 0, 0),
        )
    };
    let international = |science, culture| {
        sent(
            InternationalRoute,
            Yields::whole(0, 0, 0, science, culture, 0),
        )
    };
    let gold = Yields::whole(0, 0, 1, 0, 0, 0);
    match key {
        "caravansaries" => vec![sent(Always, gold + gold)],
        "triangular_trade" => vec![sent(Always, Yields::whole(0, 0, 4, 0, 0, 1))],
        "trade_confederation" => vec![international(1, 1)],
        "collectivization" => vec![domestic(4, 2)],
        "ecommerce" => vec![sent(Always, Yields::whole(0, 2, 5, 0, 0, 0))],
        "isolationism" => vec![
            domestic(2, 2),
            ModifierDef::flag(RuleFlag::SettlementDisabled, Always),
        ],
        "market_economy" => vec![
            international(2, 2),
            effect(
                City,
                TradeSent,
                InternationalRoute,
                PerDestinationResource(ResourceClass::Luxury, gold),
            ),
            effect(
                City,
                TradeSent,
                InternationalRoute,
                PerDestinationResource(ResourceClass::Strategic, gold),
            ),
        ],
        "raj" => vec![
            effect(
                Player,
                YieldFlat,
                Always,
                PerSuzerainty(Yields::whole(0, 0, 2, 2, 2, 2)),
            ),
            sent(CityStateRoute, gold + gold),
        ],
        "democracy" | "wisselbanken" => {
            let amount = if key == "democracy" { 4 } else { 2 };
            let y = Yields::whole(amount, amount, 0, 0, 0, 0);
            [TradeSent, TradeToDestination]
                .into_iter()
                .map(|channel| {
                    effect(
                        City,
                        channel,
                        Any(vec![AlliedRoute, SuzerainRoute]),
                        AddYields(y),
                    )
                })
                .chain(
                    (key == "wisselbanken").then(|| effect(Player, AlliancePoints, Always, Add(1))),
                )
                .collect()
        }
        "letters_of_marque" => vec![
            effect(Player, TradeYieldPercent, Always, AddPercent(-50)),
            effect(Unit, PlunderYieldPercent, Always, AddPercent(100)),
            effect(
                Unit,
                MovementAllowance,
                UnitClass(Class::NavalRaider),
                Add(2),
            ),
            effect(
                City,
                UnitProductionPercent,
                All(vec![
                    UnitClass(Class::NavalRaider),
                    UnitEraAtMost(Era::Information),
                ]),
                AddPercent(100),
            ),
        ],
        "online_communities" => vec![effect(Player, TradeTourismPercent, Always, AddPercent(50))],
        _ => Vec::new(),
    }
}
