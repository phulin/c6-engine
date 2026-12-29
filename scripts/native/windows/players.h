// The host normally supplies these settings separately from a GameCore
// stream. Both pinned seed-42 openings have this slot order.
static const char *civs[64] = {
    "AMERICA",  "JAPAN",   "ROME",  "CHINA", "BRAZIL", "SCYTHIA", "KABUL",    "BRUSSELS",
    "LISBON",   "PRESLAV", "NAZCA", "FEZ",   "KANDY",  "JAKARTA", "RAPA_NUI", [62] = "FREE_CITIES",
    "BARBARIAN"};
static const char *leaders[6] = {"T_ROOSEVELT", "HOJO", "TRAJAN", "QIN", "PEDRO", "TOMYRIS"};

static void setup(void) {
    int standard = !strcmp(getenv("C6_SPEED"), "standard");
    void *cfg = PTR(core, 0xb8aa78);
    // Native TypedVariant game keys for hotseat, game speed and max turns.
    void *map = PTR(cfg, 0x88);
    METHOD(map, 0x128, void, int, int)(map, I(core, 0xb8c44c), 0xc67cee3);
    METHOD(map, 0x128, void, int, int)(map, I(core, 0xb8c42c), standard ? 0x138c84f1 : 0x9daded50);
    METHOD(map, 0x128, void, int, int)(map, I(core, 0xb8c414), standard ? 500 : 250);
    CALL(0x165b40, void, void *, char *)(cfg, "RULESET_EXPANSION_2");
    CALL(0x165b70, void, void *, int)(cfg, 0);
    for (int i = 0; i < 64; i++) {
        if (!civs[i])
            continue;
        void *p = CALL(0x164d60, void *, void *, int)(cfg, i);
        char name[96];
        sprintf(name, "CIVILIZATION_%s", civs[i]);
        CALL(0x16b280, void, void *, char *)(p, name);
        sprintf(name, "LEADER_%s%s", i >= 6 && i < 62 ? "MINOR_CIV_" : "",
                i < 6 ? leaders[i] : civs[i]);
        CALL(0x16b660, void, void *, char *)(p, name);
        sprintf(name, "CIVILIZATION_LEVEL_%s",
                i < 6     ? "FULL_CIV"
                : i == 62 ? "FREE_CITIES"
                : i == 63 ? "TRIBE"
                          : "CITY_STATE");
        CALL(0x16b1b0, void, void *, char *)(p, name);
        METHOD(PTR(p, 16), 0x128, void, int, int)(PTR(p, 16), I(core, 0xb8d650), 0xf54624af);
        CALL(0x16b9a0, void, void *, int)(p, i);
        CALL(0x16aae0, void, void *)(p);
        CALL(0x16aac0, void, void *, int)(p, 1);
        unsigned level = i < 6     ? 0x253718b0
                         : i == 62 ? 0x04e6b0a0
                         : i == 63 ? 0xd959ec24
                                   : 0xc2577075;
        if (CALL(0x169cd0, unsigned, void *)(p) != level)
            ExitProcess(115);
    }
}
static int allowance(void *self, int player, int cap) {
    (void)self;
    (void)player;
    (void)cap;
    return 2;
}
