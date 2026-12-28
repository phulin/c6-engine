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

The control supplies positive scores that produce those tiers. Repeat
the prior net change of seven and one respectively for other income
and transactions. Standard duration places settlement on 217. Both
resulting balances agree. Actual scores, individual gifts and ordinary
income components are unknown.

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
The T211 balance falls from 453 to 268. The net series does not separate
Congress votes and refunds, deals, alliances or grievance penalties.
The seven-point change used alongside the two aid awards remains a
reconstruction.
