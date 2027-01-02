static void write_roster(void) {
    int comma = 0;
    for (int id = 0; id < 65; id++) {
        void *p = player(id);
        if (!p)
            continue;
        void *u = PTR(p, 0x6c8);
        // Each vector entry is a pointer to a block of eight slots.
        // Its byte length therefore equals the total slot capacity.
        size_t n = (uintptr_t)PTR(u, 0xa0) - (uintptr_t)PTR(u, 0x98);
        if (n > 65536 || n % 8)
            ExitProcess(123);
        for (unsigned j = 0; j < n; j++) {
            void *v = CALL(0x2c4360, void *, void *, int)(u, j);
            if (!v)
                continue;
            if (comma++)
                fputc(',', trace);
            state(v);
        }
    }
    fputs("]}\n", trace);
    if (fflush(trace) || ferror(trace))
        ExitProcess(124);
}

static unsigned frames;
static void snapshot(void *context, int final) {
    char file[64];
    snprintf(file, sizeof file, "state-%06u.bin.gz", frames++);
    Stream out;
    open_stream(out, 16 * 1024 * 1024);
    int res = CALL(0x5916e0, int, void *, void *, int)(context, out, 0);
    if (res || !out[2] || out[2] > out[3])
        ExitProcess(121);
    // A path inspection needs the same serialization and event order,
    // but can omit the duplicate save files for a previously recorded game.
    if (routes && getenv("C6_ROUTES_ONLY")) {
        file[0] = 0;
    } else {
        gzFile f = gzopen(file, "wb1");
        if (!f || out[2] > INT_MAX ||
            gzwrite(f, (void *)out[1], (unsigned)out[2]) != (int)out[2] || gzclose(f))
            ExitProcess(122);
    }
    // A reader following the live trace must see every input up to this save.
    if (fflush(deals) || fflush(origins) || fflush(draws) || (routes && fflush(routes)))
        ExitProcess(124);
    row("frame");
    fprintf(trace, ",\"file\":\"%s\",\"size\":%llu,\"terminal\":%s,\"units\":[", file, out[2],
            final ? "true" : "false");
    close_stream(out);
    write_roster();
}

static void finish_recording(void) {
    if (depth || ferror(trace) || ferror(origins) || ferror(draws) || ferror(deals) ||
        (routes && (ferror(routes) || fclose(routes))) || fclose(origins) || fclose(deals) ||
        fclose(draws) || fclose(trace))
        ExitProcess(94);
    ExitProcess(0);
}

static void six_play(void *context) {
    pm = CALL(0x306b80, void *, void)();
    void *game = PTR(core, 0xb8aa68), *vm = PTR(game, 0x258);
    if (getenv("C6_RELOAD")) {
        row("reload");
        fprintf(trace, ",\"winner\":%d,\"victory\":%d,\"units\":[", I(vm, 4), I(vm, 8));
        write_roster();
        ExitProcess(fclose(trace) ? 94 : 0);
    }
    int end = CALL(0x63d0e0, int, void *)(game);
    fprintf(stderr, "SIX end %d victory mask %x\n", end, I(PTR(vm, 0x20), 0));
    row("header");
    fprintf(trace,
            ",\"schema\":\"windows-xp2-six-v1\",\"speed\":\"%s\",\"end_turn\":%d,"
            "\"victory_mask\":%d,\"seats\":[",
            getenv("C6_SPEED"), end, I(PTR(vm, 0x20), 0));
    for (int i = 0; i < 64; i++) {
        void *p = player(i);
        if ((p != NULL) != (*civs[i] != 0))
            ExitProcess(103);
        if (!p)
            continue;
        int team = CALL(0x2f81c0, int, void *)(p);
        int human = CALL(0x2f9820, unsigned char, void *)(p);
        int major = CALL(0x2f9860, unsigned char, void *)(p);
        fprintf(stderr, "SIX owner=%d team=%d major=%d human=%d\n", i, team, major, human);
        if (human || major != (i < 6) || team != (i < 15 ? i : i - 47) || B(p, 0x288))
            ExitProcess(104);
        fprintf(trace, "%s{\"owner\":%d,\"team\":%d,\"civ\":\"%s\",\"leader\":\"%s\",\"human\":false,\"major\":%s}",
                i ? "," : "", i, team, civs[i], leaders[i], major ? "true" : "false");
    }
    fputs("]}\n", trace);
    observe_start();
    int through = routes ? atoi(getenv("C6_ROUTES_THROUGH")) : 0;
    int last = 0;
    unsigned last_step = 0;
    // Drive the synchronized update and loopback message queue only.
    // Never submit a game action or end a seat's turn from the harness.
    for (steps = 0; steps < 20000; steps++) {
        int current = I(game, 0xc0), winner = I(vm, 4), victory = I(vm, 8);
        if (current != last || winner != -1) {
            if (current != last && current != last + 1)
                ExitProcess(105);
            fprintf(stderr, "SIX step %u turn %d winner %d type %d\n", steps, current, winner,
                    victory);
            snapshot(context, winner != -1);
            if (routes && current > through && winner == -1) {
                // Intentionally no victory footer on a diagnostic prefix.
                finish_recording();
            }
            if (winner != -1) {
                if (winner < 0 || winner >= 6 || victory < 0 || victory >= 7 || depth)
                    ExitProcess(106);
                row("footer");
                fprintf(trace, ",\"winner\":%d,\"victory\":%d,\"frames\":%u}\n", winner, victory,
                        frames);
                finish_recording();
            }
            last = current;
            last_step = steps;
        }
        if (steps - last_step > 256 || current > 550)
            ExitProcess(109);
        if (CALL(0x5905e0, unsigned char, void *)(context))
            CALL(0x590790, void, void *)(context);
        else
            CALL(0x4afc0, void, void)();
        if (depth || rearm)
            ExitProcess(110);
    }
    ExitProcess(99);
}
