"""Replay the native loader's ordered database actions on the Windows host."""

import hashlib
import json

from xml.etree import ElementTree as ET

# All standard gameplay packs. Scenario, cosmetic and optional mode packages
# are independent of the Gathering Storm ruleset.
STANDARD = {
    "australia", "aztec_montezuma", "babylon", "byzantium_gaul", "catherinedemedici",
    "ethiopia", "expansion1", "expansion2", "grancolombia_maya", "indonesia_khmer",
    "kublaikhan_vietnam", "macedonia_persia", "nubia_amanitore", "poland_jadwiga",
    "portugal", "teddyroosevelt", "vikingslandmarks",
    "greatbuilders", "greatnegotiators", "greatwarlords", "juliuscaesar",
    "rulersofchina", "rulersofengland", "rulersofthesahara",
}


def identity(data):
    return hashlib.sha256(json.dumps(data, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


# Pinned standard Gathering Storm actions. The same relative filename can
# occur in several packs and a single component may have several criteria.
CONFIGURATION = """
AztecMontezumaSettings
IndonesiaKhmerSettings
VIKINGSLANDMARKS_SETTINGS
PolandJadwigaSettings
NubiaSettings
MacedoniaSettings
AustraliaSettings
Expansion1Settings
Expansion2Settings
TeddyRooseveltSettings
RulersOfEnglandSettings
GreatNegotiatorsSettings
RulersOfChinaSettings
RulersOfTheSaharaSettings
GranColombiaMayaSettings
JuliusCaesarSettings
ByzantiumGaulSettings
KublaiKhanVietnamSettings
KublaiKhanVietnamSettings_Mongolia
CatherineDeMediciSettings
GreatWarlordsSettings
EthiopiaSettings
BabylonSettings
GreatBuildersSettings
PortugalSettings
""".split()
GAMEPLAY = """
Expansion2Core
AztecMontezumaGameplay
AztecMontezumaGameplay_XP2
IndonesiaKhmerGameplay
IndonesiaKhmerGameplay_XP2
VIKINGSLANDMARKS_DATA
VIKINGLANDMARKS_DATA_XP2
PolandJadwigaGameplay
PolandJadwigaGameplay_XP2
NubiaGameplay_XP2
MacedoniaGameplay_XP2
AustraliaGameplay
AustraliaGameplay_XP2
Expansion1_MajorContent
Expansion1_XP2
Expansion2CoreContent
Expansion2MajorContent
TeddyRooseveltGameplay
TeddyRooseveltGameplay_XP2
RulersOfEnglandGameplay
RulersOfEnglandGameplay_XP2
GreatNegotiatorsGameplay
GreatNegotiatorsGameplay_XP2
RulersOfChinaGameplay
RulersOfChinaGameplay_XP2
RulersOfTheSaharaGameplay
RulersOfTheSaharaGameplay_XP2
GranColombiaMayaGameplay
GranColombiaMayaGameplay_Macedonia
GranColombiaMayaGameplay_XP2
JuliusCaesarGameplay
JuliusCaesarGameplay_XP2
ByzantiumGaulGameplay
ByzantiumGaulGameplay_XP2
KublaiKhanVietnamGameplay
KublaiKhanVietnamGameplay_Mongolia
KublaiKhanVietnamGameplay_XP1
KublaiKhanVietnamGameplay_XP2
CatherineDeMediciGameplay
GreatWarlordsGameplay
GreatWarlordsGameplay_Nader
GreatWarlordsGameplay_XP2
GreatWarlordsGameplay_XP2_Nader
EthiopiaGameplay
EthiopiaGameplay_XP2
BabylonGameplay
BabylonGameplay_XP2
BabylonGameplay_GranColombia_Maya
GreatBuildersGameplay
GreatBuildersGameplay_Byzantium
GreatBuildersGameplay_XP2
PortugalGameplay
PortugalGameplayXP2
PortugalGameplay_XP2
""".split()


def database_actions(assets):
    actions = {}
    for descriptor in (assets / "DLC").glob("*/*.modinfo"):
        if descriptor.parent.name.lower() not in STANDARD:
            continue
        mod = ET.parse(descriptor)
        for phase in ("FrontEndActions", "InGameActions"):
            for action in mod.findall(phase + "/UpdateDatabase"):
                actions[action.get("id")] = descriptor.parent, mod.getroot().get("id"), action
    steps = []
    for db, order in (("configuration", CONFIGURATION), ("gameplay", GAMEPLAY)):
        for key in order:
            folder, guid, action = actions[key]
            # The Windows host imports by descending priority then path.
            for node in sorted(action.findall("File"),
                               key=lambda n: (-int(n.get("Priority", "0")), n.text.strip())):
                path = folder / node.text.strip()
                # Empty components referenced by retail descriptors but absent on disk.
                if not path.exists() and path.name in {
                    "CatherineDeMedici_Modifiers.xml", "JuliusCaesar_Districts.xml",
                    "JuliusCaesar_Modifiers.xml", "JuliusCaesar_Units.xml",
                    "RulersOfTheSahara_RemoveData.xml",
                }:
                    continue
                data = path.read_bytes()
                steps.append(dict(database=db, phase="mod_content",
                                  path=path.relative_to(assets).as_posix(),
                                  format=path.suffix[1:].lower(), sha256=hashlib.sha256(data).hexdigest(),
                                  bytes=len(data), mod_id=guid, action_id=key))
    packs = {s["path"].split("/")[1].lower() for s in steps if s["database"] == "gameplay"}
    if packs != STANDARD:
        raise ValueError(f"incomplete native gameplay content: {STANDARD - packs}")
    return steps


def configure(manifest, actions):
    # Retain the bootstrap's verified base sources, replace the entire DLC
    # sequence, and record exactly what will be passed to the native importer.
    config = manifest["configuration"]
    base = config["content_recipe"]
    sources = [s for s in base["steps"] if s["phase"] != "mod_content"] + actions
    steps = [s for db in ("configuration", "gameplay") for s in sources if s["database"] == db]
    ids = sorted({s["mod_id"] for s in actions})
    recipe = dict(format="c6.native-pack-order.v1", ruleset=base["ruleset"],
                  gamecore=base["gamecore"], selected_mod_ids=ids,
                  steps=steps, source_sequence_sha256=identity(steps))
    config.update(content_recipe=recipe, content_recipe_sha256=identity(recipe),
                  enabled_dlc_mods=ids, rules_snapshot_requested=True)
    manifest["configuration_sha256"] = identity(config)
