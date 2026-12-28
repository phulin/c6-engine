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
