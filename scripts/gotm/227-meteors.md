# GOTM 227 meteor claims and the Tank Army

Regenerate the [volcanoes extract](227.md) and select `gotm_227_meteor_tank_and_knight_upgrades`.
The two v4 showers hit 4173 on turn 77 and 1077 on 145. The submission's
v1 Gaul goody table contains ten tribal rewards and two meteor draws.
The sum agrees with the twelve GoodyHutsPopped reports. Those reports
combine both kinds of site.

The v5 modifier registry preserves two useful links through the v4 object
pool. Grant 7308 belongs to Gaesatae 4587549 and targets city 655369 at
824. Refund 7311 belongs to Tank 7077925 itself, the exempt Army at 4237.
This identifies a meteor as the source of its exemption. The records lack
a parent link between these modifiers and do not identify which strike
produced either award. The other grant's recipient is unresolved.

Turn 182 has both a site claim and the world's first Oil unit moment for
a Tank. Supply the Gaesatae at 1077 then, the settlement at 824 from
165, Ballistics and Combustion. UnitNearestOwnerCity and
GrantUnitByClassAndApplyAbility give the city a single Tank even with
zero Oil. The new unit earns the strategic moment. The site adds no
tribal village moment. The XP2 meteor modifier attaches the exemption
to that unit. FormCorps and FormArmy retain the issuing unit, whereas
Upgrade creates a fresh unit and copies permanent abilities. The direct
refund modifier is separate from those abilities.

The reports count four Tanks and two Knights. Player Stats credits two
Tank constructions, two Knights and zero Cuirassiers. For a controlled
branch supply two Oil and enough gold to upgrade both Knights directly
to Tanks. Form a Corps with the first reinforcement before upgrading the
second. A fourth Tank comes from another city grant in the control.
These orders, dates of upgrades, and the actual Composites boost remain
unknown.

XP2 Boost::Manager checks specific types through Units::GetNumUnitsOfType.
The consumed reinforcement remains in its owner's unit list until
Units::DoEndTurn. Creating the third Tank in that interval now boosts
Composites. Waiting until after the sweep leaves only two copies and
no boost at that step. General land and formation counts still omit
delayed deaths. Separate tests distinguish Machinery from Mercenaries
and check Steel when an Ironclad disappears before a Coal Mine is built.

## Remaining awards and simultaneous aid

The two intervening modifier serials 7309 and 7310 refer to ability
objects 8734 and 8736. Both resolve to unit 7077925. They give clear
terrain movement and ignore zones of control. Neither records an
additional unit. The other surviving Gaul village modifiers attach
two civic boosts and Favor to the Man-at-Arms, large Gold and a
governor title to the Horseman, and Favor to the Scout. The final
Tank at 3638 has allocation serial 131 and the Modern Armor at 4294
has 174, both later than the Army's 108. No surviving exemption
identifies either as a meteor grant. The two Knights, four Tanks,
one Modern Armor, no reported heavy cavalry loss and 33 cumulative
Oil still leave room for an earlier grant consumed by a merge or
replaced on upgrade.

Regenerate the volcanoes extract and select
`gotm_227_simultaneous_aid_awards`. The same modifier registry links
two disaster aid requests to recipients. Objects 11840 and 11841
record targets 7 and 0 with start turn 186. Both give the top Favor
award to player object 340, seat 6. Only the second awards bottom
tier Favor, to seat 7. Seat 6 has both Canadian Favor modifiers.

| Seat | T215 | T216 | T217 | Emergency Favor |
| --- | ---: | ---: | ---: | ---: |
| 6 | 296 | 303 | 710 | 400 |
| 7 | 21 | 22 | 73 | 50 |

The two v6 discussions have affirmative votes from each saved donor.
The v10 emergency records give the last scoring turn, 216, and the
final scores by seat. For target 7 the scores are −298 for Gaul, −1 for
seat 2, −932 for seat 3 and 4,600 for Canada. For target 0 the scores
are zero for seat 4, 4,600 for Canada and 600 for seat 7.

The Stats project counters give Canada 23 Send Aid completions and
seat 7 three. All other counts are zero. Supply both emergencies as
active for those completions. Each project scores 200 in every request
the donor joined. This reproduces all positive scores. Restore the
negative scores and repeat the prior net changes of seven and one
for other income and transactions. Settlement on 217 reproduces both
balances. Project dates, individual gifts and the sources of ordinary
income remain unresolved.

XP2 AddFavor uses the member modifier whenever the source implements
the emergency interface. Canada's 100 percent bonus doubles both
100-point grants. It also applies to other scored competitions and
hostile emergency rewards, including the target's. Village Favor
has a different source. The separate recurring conversion uses one
Favor per 100 Tourism, after Stats converts a cultural ally's share
to a percentage of city output. The synthetic World Games control
checks this threshold separately from the doubled competition award.

## Canadian Tourism and Favor

Regenerate the volcanoes extract and select `gotm_227_canadian_rinks`.
The three active Ice Hockey Rink Amenity modifiers in 789666 resolve to
v3 improvements. Their saved city references match the city summaries.
All three Stadium modifiers have empty subject lists. A fourth rink at
682 is pillaged.

| Plot | City center | Adjacent snow or tundra | T205 Tourism | T206 Tourism |
| --- | --- | ---: | ---: | ---: |
| 751 | 834 | 6 | 0 | 6 |
| 754 | 838 | 6 | 0 | 6 |
| 764 | 933 | 4 | 16 | 14 |

The control gives Canada Colonialism, the three sites on the submission
terrain, then Flight on turn 206. The first two cities match all 34
Tourism observations from 205 through 221. At 933 the test checks the
rink's four Culture only. Other city sources and the dates of Flight,
construction and pillaging are unresolved.

XP2 Map Improvement Builder counts pillaged copies toward OnePerCity.
City Culture blocks swapping such a plot. PlotAdjacentBuildingTypeMatches
checks each neighbor's building location and pillage state. Any qualifying
Stadium adds four Culture once. A separate control checks both adjacent
cities, pillage and Professional Sports.

Canada's twelve cities report 144 total Tourism on each of 215–217.
That accounts for one Favor before any cultural alliance contribution.
At 221, object 351 grants the unique Nazca bonus to player 340 and
modifier 9826 enables Nazca Lines. The snapshot cannot date that
suzerainty. The eight CO2 series in hazards_227.py give Canadian
changes of 3, 3 and 4 against world totals of 63, 59 and 58 on turns
215–217. All three averages truncate to seven and none of the three
intervals incurs a pollution penalty. The last change of 49 minus 41
is also below the recorded average of ten.

## Congress and lifetime Favor

Regenerate the volcanoes extract and select
`gotm_227_congress_receipts_and_activation_totals`. The v11 Congress
record dates the regular session to turn 210. Its effects appear in
the turn 211 balances. The three v7 resolutions record every seat's
option, target and vote count. The winning choices are Military
Advisory A for Melee, Trade Treaty A for Gaul and Diplomatic Victory
A for seat 4. All eight seats voted for the World's Fair.

| Seat | Entering | Charged | Refunded | After vote | T211 | Other net | Gross receipts at save | Stats gains at save |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 266 | 210 | 0 | 56 | 78 | +22 | 1625 | 1132 |
| 1 | 429 | 390 | 50 | 89 | 91 | +2 | 1084 | 662 |
| 2 | 98 | 70 | 15 | 43 | 46 | +3 | 624 | 448 |
| 3 | 65 | 60 | 30 | 35 | 39 | +4 | 397 | 321 |
| 4 | 151 | 150 | 0 | 1 | 5 | +4 | 594 | 541 |
| 5 | 392 | 320 | 155 | 227 | 234 | +7 | 1284 | 868 |
| 6 | 453 | 370 | 180 | 263 | 268 | +5 | 2224 | 1765 |
| 7 | 44 | 30 | 5 | 19 | 21 | +2 | 317 | 268 |

Canada cast one vote for Melee, seven for trade with seat 5, six for
itself and two for the Fair. Standard costs are 0, 210, 150 and 10.
Both losing targets matched the winning option, returning 105 and 75.
The 185 decrease includes a further five Favor from unidentified sources.

Player Congress v12 stores every positive receipt, including refunds.
Stats v27 adds only positive differences between activation balances.
The replay restores the reported balances outside the vote and checks
all eight Stats totals. Seats 2–7 still have the turn 220 activation
sample at submission. Seat 1 is unchanged across the last two intervals.
The gross column comes directly from the save. Only the receipts for
the reconstructed intervals can be checked without a full transaction
history. The Nobel Peace score uses positive activation changes.
