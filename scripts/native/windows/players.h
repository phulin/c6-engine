// The host supplies the seat configuration separately from the GameCore stream.
static char civs[64][48], leaders[64][48];

static void setup(int fresh) {
    FILE *slots = fopen(fresh ? "majors.tsv" : "seats.tsv", "r");
    if (!slots)
        ExitProcess(114);
    for (int i = 0; i < (fresh ? 6 : 64); i++) {
        if (i >= 15 && i < 62)
            continue;
        int owner;
        if (fscanf(slots, "%d %47[A-Z0-9_] %47[A-Z0-9_]", &owner, civs[i], leaders[i]) != 3 ||
            owner != i)
            ExitProcess(114);
    }
    fclose(slots);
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
        if (!*civs[i]) {
            if (fresh) {
                void *p = CALL(0x164d60, void *, void *, int)(cfg, i);
                METHOD(PTR(p,16), 0x130, void, int, int)(PTR(p,16), I(core,0xb8d668), 2);
            }
            continue;
        }
        void *p = CALL(0x164d60, void *, void *, int)(cfg, i);
        char name[96];
        sprintf(name, "CIVILIZATION_%s", civs[i]);
        CALL(0x16b280, void, void *, char *)(p, name);
        sprintf(name, "LEADER_%s", leaders[i]);
        CALL(0x16b660, void, void *, char *)(p, name);
        sprintf(name, "CIVILIZATION_LEVEL_%s",
                i < 6     ? "FULL_CIV"
                : i == 62 ? "FREE_CITIES"
                : i == 63 ? "TRIBE"
                          : "CITY_STATE");
        CALL(0x16b1b0, void, void *, char *)(p, name);
        METHOD(PTR(p, 16), 0x128, void, int, int)(PTR(p, 16), I(core, 0xb8d650), 0xf54624af);
        CALL(0x16b9a0, void, void *, int)(p, i >= 62 && getenv("C6_INSTALLED") ? i - 47 : i);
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
    return 1; // AllowanceTypes::Full for every installed pack.
}
