// XP2 registers the GameCore Lua libraries on the original host's Havok
// thread. Resolve map includes against the staged Windows script files.
static void *library;
static int (*load)(void *, const char *, size_t, const char *);
static int (*pcall)(void *, int, int, int);
static const char *(*str)(void *, int, size_t *);
static void (*pushfn)(void *, int (*)(void *), int, const char *, int, int);
static void (*setfield)(void *, int, const char *);
static int run_script(void *L, const char *name) {
    char path[384];
    snprintf(path, sizeof path, "scripts/%s%s", name, strchr(name, '.') ? "" : ".lua");
    FILE *f = fopen(path, "rb");
    if (!f) {
        fprintf(stderr, "LUA missing %s\n", path);
        return 0;
    }
    fprintf(stderr, "LUA running %s\n", path);
    fseek(f, 0, SEEK_END);
    long n = ftell(f);
    rewind(f);
    char *s = malloc(n + 1);
    if (!s || fread(s, 1, n, f) != (size_t)n)
        ExitProcess(134);
    fclose(f);
    int skip = n >= 3 && !memcmp(s, "\xef\xbb\xbf", 3) ? 3 : 0;
    int status = load(L, s + skip, n - skip, name);
    free(s);
    if (!status)
        status = pcall(L, 0, 0, 0);
    if (status)
        fprintf(stderr, "LUA error %d %s\n", status, str(L, -1, NULL));
    return !status;
}
static int include_script(void *L) {
    if (!run_script(L, str(L, 1, NULL)))
        ExitProcess(135);
    return 0;
}
static int log_lua(void *L) {
    fprintf(stderr, "LUA print %s\n", str(L, 1, NULL));
    return 0;
}
static int load_file(void *self, void *L, const wchar_t *path) {
    (void)self;
    fprintf(stderr, "LUA load %ls\n", path);
    HMODULE lua = GetModuleHandleW(L"HavokScript_FinalRelease.dll");
    load = (void *)GetProcAddress(lua, "?luaL_loadbuffer@@YAHPEAUlua_State@@PEBD_K1@Z");
    pcall = (void *)GetProcAddress(lua, "?lua_pcall@@YAHPEAUlua_State@@HHH@Z");
    str = (void *)GetProcAddress(lua, "?lua_tolstring@@YAPEBDPEAUlua_State@@HPEA_K@Z");
    pushfn = (void *)GetProcAddress(lua, "?hks_pushcclosure@@YAXPEAUlua_State@@P6AH0@ZHPEBDHH@Z");
    setfield = (void *)GetProcAddress(lua, "?lua_setfield@@YAXPEAUlua_State@@HPEBD@Z");
    METHOD(library, 16, void, void *)(library, L);
    pushfn(L, include_script, 0, "include", 0, 0);
    setfield(L, -10002, "include");
    pushfn(L, log_lua, 0, "print", 0, 0);
    setfield(L, -10002, "print");
    char name[128];
    snprintf(name, sizeof name, "%ls", path);
    if (!run_script(L, name))
        ExitProcess(139);
    return 1;
}
static int script_exists(void *self, const wchar_t *name, int redirect) {
    (void)self;
    (void)redirect;
    return !wcscmp(name, L"WorldCongress.lua");
}
static int script_count(void *self) {
    (void)self;
    return 1;
}
static const wchar_t *gameplay_script(void *self, int index) {
    (void)self;
    return index ? NULL : L"WorldCongress.lua";
}
static uintptr_t script_vtable[32];
__declspec(dllimport) unsigned long crc32(unsigned long, const unsigned char *, unsigned);
static unsigned key(const char *name) {
    return ~crc32(0, (const unsigned char *)name, (unsigned)strlen(name));
}
static void integer(void *map, const char *name, int v) {
    METHOD(map, 0x130, void, unsigned, int)(map, key(name), v);
}
static void seed_value(void *map, const char *name, unsigned v) {
    METHOD(map, 0x128, void, unsigned, unsigned)(map, key(name), v);
}
static void *variant(void *map, const char *name) {
    return METHOD(map, 0x58, void *, unsigned)(map, key(name));
}
static void new_game(void *context, void *engine) {
    unsigned seed = atoi(getenv("C6_NEW_SEED"));
    uintptr_t *slots = PTR(engine, 0);
    slots[41] = slots[42] = (uintptr_t)disabled;
    slots[37] = (uintptr_t)disabled;
    fprintf(stderr, "NEW setup %u\n", seed);
    setup(1);
    void *cfg = PTR(core, 0xb8aa78), *g = PTR(cfg, 0x88), *m = PTR(cfg, 0xc30);
    seed_value(g, "GAME_SYNC_RANDOM_SEED", seed);
    integer(g, "CITY_STATE_COUNT", 9);
    seed_value(g, "GAME_HANDICAP", key("DIFFICULTY_PRINCE"));
    seed_value(g, "GAME_START_ERA", key("ERA_ANCIENT"));
    METHOD(m, 0x108, void, unsigned, const char *)(m, key("MAP_SCRIPT"), "Pangaea.lua");
    seed_value(m, "MAP_SIZE", key("MAPSIZE_SMALL"));
    seed_value(m, "RANDOM_SEED", seed);
    const char *keys[] = {"world_age",
                          "temperature",
                          "rainfall",
                          "sea_level",
                          "resources",
                          "start",
                          "MAP_MIN_MAJOR_PLAYERS",
                          "MAP_MAX_MAJOR_PLAYERS",
                          "MAP_MIN_MINOR_PLAYERS",
                          "MAP_MAX_MINOR_PLAYERS"};
    const int vals[] = {2, 2, 2, 2, 2, 1, 2, 10, 0, 14};
    for (unsigned i = 0; i < 10; i++)
        integer(m, keys[i], vals[i]);
    // ResolveRandomValues and ResolveDependentValues choose the city-states
    // and assign teams. Keep the resulting configuration through startup.
    CALL(0x590620, void, void *, unsigned)(context, seed);
    if (!CALL(0x22cf40, unsigned char, void *)(cfg))
        ExitProcess(131);
    if (!CALL(0x22bff0, unsigned char, void *)(cfg))
        ExitProcess(132);
    FILE *file = fopen("seats.tsv", "w");
    if (!file)
        ExitProcess(136);
    for (int i = 0; i < 64; i++) {
        void *p = CALL(0x164d60, void *, void *, int)(cfg, i);
        if (!CALL(0x16a970, unsigned char, void *)(p))
            continue;
        void *v = variant(PTR(p, 16), "CIVILIZATION_TYPE_NAME");
        void *l = variant(PTR(p, 16), "LEADER_TYPE_NAME");
        if (!v || !PTR(v, 8))
            ExitProcess(137);
        const char *civ = (const char *)PTR(v, 8) + 13;
        const char *leader = l && PTR(l, 8) ? (const char *)PTR(l, 8) + 7 : civ;
        if (i < 6 && (strcmp(civs[i], civ) || strcmp(leaders[i], leader)))
            ExitProcess(138);
        snprintf(civs[i], sizeof civs[i], "%s", civ);
        snprintf(leaders[i], sizeof leaders[i], "%s", leader);
        fprintf(file, "%d\t%s\t%s\n", i, civ, leader);
    }
    fclose(file);
    void *scripts = PTR(core, 0xb8aa88);
    memcpy(script_vtable, PTR(scripts, 0), sizeof script_vtable);
    script_vtable[2] = (uintptr_t)disabled;
    script_vtable[4] = (uintptr_t)script_exists;
    script_vtable[3] = (uintptr_t)load_file;
    script_vtable[5] = (uintptr_t)script_count;
    script_vtable[6] = (uintptr_t)gameplay_script;
    PTR(scripts, 0) = script_vtable;
    library = CALL(0x590440, void *, void *)(context);
    fprintf(stderr, "NEW initializing\n");
    if (!CALL(0x590610, unsigned char, void *, void *, void *)(context, NULL, NULL))
        ExitProcess(133);
    fprintf(stderr, "NEW post\n");
    CALL(0x590780, void, void *, int)(context, 0);
}
