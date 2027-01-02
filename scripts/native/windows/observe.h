// Synchronous Wine debugger for this single-threaded host. Break at the
// native decision boundary, let the original instruction single-step, then
// re-arm. No changes to game arguments, results or on-disk binaries.
typedef enum {
    UNIT_OP,
    UNIT_CMD,
    EXECUTE,
    MOVES,
    ATTACKS,
    DAMAGE,
    FINISH,
    CITY_CMD,
    CITY_OP,
    BUILD,
    REMOVE,
    POP,
    CLEAR,
    PLAYER_OP,
    TURN,
    CHOICE,
    QUEUE,
    DIPLO,
    GAME,
    ENVOY,
    GOVERNOR,
    SESSION,
    STATEMENT,
    DEAL,
    PATH_ADD,
    PATH_COPY,
    DRAW,
    CONTROLLER,
    TECH_REVIEW, RELIGION_CREATED, BELIEF_EARNED,
    POLICY_REVIEW,
    NEXT_CIVIC,
    MISSION_OFFER,
    MISSION_REPLY
} Family;
typedef struct {
    unsigned rva;
    const char *name;
    Family kind;
} Site;
static FILE *draws, *routes, *deals, *origins;
static unsigned inspect_action;
static const Site sites[] = {
    {0x57960, "path_add", PATH_ADD},
    {0x58a328, "deal", DEAL},
    {0x57c50, "path", PATH_COPY},
    {0x5fa040, "draw", DRAW},
    {0x401340, "controller", CONTROLLER},
    {0x4fa7e0, "tech_added", TECH_REVIEW},
    {0x4ee820, "religion_created", RELIGION_CREATED},
    {0x4eebd0, "belief_earned", BELIEF_EARNED},
    {0x4182b0, "policy_review", POLICY_REVIEW},
    {0x41891b, "next_civic", NEXT_CIVIC}, // CultureAi's highest rated choice
    {0x418add, "next_civic", NEXT_CIVIC}, // random fallback
    // SetDelegation and SetEmbassy call the host AI synchronously.
    // Sample both sides of ProcessAction, before the treasury check.
    {0x181efb, "offer_delegation", MISSION_OFFER},
    {0x181f00, "mission_reply", MISSION_REPLY},
    {0x1825db, "offer_embassy", MISSION_OFFER},
    {0x1825e0, "mission_reply", MISSION_REPLY},
    {0x187ee0, "diplomatic_action", SESSION},
    {0x184060, "diplomatic_statement", STATEMENT},
    {0x183f60, "diplomatic_response", STATEMENT},
    {0x3f9c0, "unit_operation", UNIT_OP},
    {0x3ed70, "unit_command", UNIT_CMD},
    {0x41980, "unit_start", EXECUTE},
    {0x650da0, "restore_moves", MOVES},
    {0x650d80, "restore_attacks", ATTACKS},
    {0x3a5a60, "damage", DAMAGE},
    {0x3a3120, "finish_moves", FINISH},
    {0x13e60, "city_command", CITY_CMD},
    {0x14010, "city_operation", CITY_OP},
    {0xf4d70, "production", BUILD},
    {0x1032d0, "production_remove", REMOVE},
    {0x1014c0, "production_pop", POP},
    {0xfb9b0, "production_clear", CLEAR},
    {0x30d330, "player_operation", PLAYER_OP},
    {0x5ca80, "activate", TURN},
    {0x5cb00, "deactivate", TURN},
    {0x336230, "research", CHOICE},
    {0x2855d0, "civic", CHOICE},
    {0x335f70, "research_queue", QUEUE},
    {0x285360, "civic_queue", QUEUE},
    {0x2849f0, "government", CHOICE},
    {0x2859c0, "slot_policy", CHOICE},
    {0x2a1f90, "declare_war", DIPLO},
    {0x2aab70, "make_peace", DIPLO},
    {0x2aff80, "delegation", DIPLO},
    {0x2b0100, "embassy", DIPLO},
    {0x2afea0, "friendship", DIPLO},
    {0x2b0040, "denounce", DIPLO},
    {0x2ead90, "envoy", ENVOY},
    {0x20d950, "recruit_person", GAME},
    {0x20dbf0, "reject_person", GAME},
    {0x242d00, "found_pantheon", GAME},
    {0x242ed0, "found_religion", GAME},
    {0x2dcfb0, "appoint_governor", GOVERNOR},
    {0x2dd340, "assign_governor", GOVERNOR},
    {0x2df340, "promote_governor", GOVERNOR},
};
#define NSITES (sizeof(sites) / sizeof(*sites))
static unsigned char original[NSITES];
static unsigned char *rearm;
static void *pm;

static void *player(int i) {
    return i < 0 || i >= 65 || I(PTR(pm, 0x2b48), i * 4) == -1 ? NULL : PTR(PTR(pm, 0x20), i * 8);
}
static void *lookup_unit(int owner, int id) {
    void *p = player(owner);
    if (!p)
        return NULL;
    void *u = CALL(0x2c4360, void *, void *, int)(PTR(p, 0x6c8), id & 65535);
    return u && I(u, 0xb0) == id ? u : NULL;
}
static void packet(Request *req, Family kind) {
    fprintf(trace, ",\"handler\":%d,\"flags\":%u", req->id, req->flags);
    // Commands have alignment padding where operations store a secondary ID.
    if (kind != UNIT_CMD && kind != CITY_CMD)
        fprintf(trace, ",\"secondary\":%d", req->secondary);
    fputs(",\"parameters\":", trace);
    void *p = req->parameters;
    if (!p) {
        fputs("null", trace);
        return;
    }
    Stream out;
    open_stream(out, 128);
    METHOD(p, 0x20, void, void *)(p, out);
    fprintf(trace, "{\"vtable\":%llu,\"wire\":\"", (uintptr_t)PTR(p, 0) - (uintptr_t)core);
    hex_data(trace, (void *)out[1], out[2]);
    fputs("\"}", trace);
    close_stream(out);
}
static void patch(unsigned char *p, unsigned char op) {
    DWORD old;
    if (!VirtualProtect(p, 1, PAGE_EXECUTE_READWRITE, &old))
        ExitProcess(111);
    *p = op;
    if (!VirtualProtect(p, 1, old, &old))
        ExitProcess(111);
    FlushInstructionCache(GetCurrentProcess(), p, 1);
}
typedef struct {
    unsigned char *pc, opcode;
    uintptr_t stack;
    int owner, id;
    unsigned index;
} Return;
static Return waiting[64];
static unsigned depth;

// CultureAi's civic callback wraps both policy selection and QueueNextCivic.
// A slot notification can recurse while SetGovernment is still on the stack.
static Return reactions[32];
static unsigned nesting, serial;
static void reaction_begin(CONTEXT frame, int owner) {
    if (nesting == 32) ExitProcess(115);
    frame.Rip = *(DWORD64 *)frame.Rsp;
    frame.Rsp += sizeof(DWORD64);
    unsigned caller = (unsigned)(frame.Rip - (uintptr_t)core);
    if (caller == 0x41a41a) {
        DWORD64 image, base;
        void *data;
        PRUNTIME_FUNCTION fn = RtlLookupFunctionEntry(frame.Rip, &image, NULL);
        if (!fn) ExitProcess(115);
        RtlVirtualUnwind(UNW_FLAG_NHANDLER, image, frame.Rip, fn, &frame, &data, &base, NULL);
    }
    unsigned char *pc = (unsigned char *)frame.Rip;
    unsigned parent = nesting ? reactions[nesting-1].index : 0;
    reactions[nesting++] = (Return){pc, *pc, frame.Rsp, owner, 0, ++serial};
    fprintf(origins, ",\"scope\":%u,\"parent\":%u,\"caller\":\"%x\"", serial, parent, caller);
    patch(pc, 0xcc);
}
static void enclosing_reaction(void) {
    if (nesting) fprintf(origins, ",\"scope\":%u", reactions[nesting-1].index);
}

// Record the native callers separately so diagnostic captures retain the
// same event numbers, request bytes and draw log. Walk a copy of the entry
// context. Only GameCore-relative return addresses leave the host.
static void origin(CONTEXT entry, const char *name, void *rng) {
    fprintf(origins, "{\"event_index\":%u,\"name\":\"%s\"", index_, name);
    enclosing_reaction();
    if (rng)
        fprintf(origins, ",\"draw\":%u", (unsigned)I(rng, 12));
    if (depth)
        fprintf(origins, ",\"parent_action\":%u", waiting[depth - 1].index);
    fputs(",\"callers\":[", origins);
    // The first instruction has not run. The top word is the return address.
    entry.Rip = *(DWORD64 *)entry.Rsp;
    entry.Rsp += sizeof(DWORD64);
    for (int n = 0; n < 16; ++n) {
        DWORD64 image, frame;
        void *data;
        PRUNTIME_FUNCTION fn = RtlLookupFunctionEntry(entry.Rip, &image, NULL);
        if (!fn || image != (uintptr_t)core)
            break;
        fprintf(origins, "%s\"%x\"", n ? "," : "", (unsigned)(entry.Rip - image));
        RtlVirtualUnwind(UNW_FLAG_NHANDLER, image, entry.Rip, fn, &entry, &data, &frame, NULL);
    }
    fputs("]}\n", origins);
}

static void observe(const Site *s, CONTEXT *r) {
    void *a = (void *)r->Rcx, *b = (void *)r->Rdx, *c = (void *)r->R8, *d = (void *)r->R9;
    int arg = (int)r->Rdx, extra = (int)r->R8, mode = (int)r->R9;
    Family k = s->kind;
    // CityBuild::UpdateWorkingContract can drop a failed request with
    // PopFront, which emits no queue-cleared event. Exclude the simulation's
    // own pops during completion, upgrades and production bans.
    if (k == POP && *(uintptr_t *)r->Rsp != (uintptr_t)core + 0x3eaa95)
        return;
    if (k == TECH_REVIEW || k == RELIGION_CREATED || k == BELIEF_EARNED) {
        int owner = I(PTR(a, 0x98), 0xd8);
        fprintf(origins, "{\"event_index\":%u,\"name\":\"%s\",\"owner\":%d", index_, s->name, owner);
        if (k == TECH_REVIEW)
            fprintf(origins, ",\"tech\":%d", arg);
        if (depth)
            fprintf(origins, ",\"parent_action\":%u", waiting[depth - 1].index);
        reaction_begin(*r, owner);
        fputs("}\n", origins);
        return;
    }
    if (k == MISSION_OFFER || k == MISSION_REPLY) {
        int sender = I((void *)r->Rdi, 0xd8), host = I((void *)r->Rsi, 0xd8);
        fprintf(origins, "{\"event_index\":%u,\"name\":\"%s\",\"owner\":%d,\"target\":%d",
                index_, s->name, k == MISSION_OFFER ? sender : host, k == MISSION_OFFER ? host : sender);
        if (k == MISSION_REPLY)
            fprintf(origins, ",\"answer\":%d", (int)r->Rax);
        fputs("}\n", origins);
        return;
    }
    if (k == CONTROLLER || k == POLICY_REVIEW || k == NEXT_CIVIC) {
        // CultureAi pushes directly into the queue. Neither path passes
        // through SetProgressingCivic. Capture the input before PushBack.
        void *ai = k == CONTROLLER ? (void *)r->Rsi : k == NEXT_CIVIC ? (void *)r->R15 : a;
        fprintf(origins, "{\"event_index\":%u,\"name\":\"%s\",\"owner\":%d",
                index_, s->name, I(PTR(ai, 0x90), 0xd8));
        if (k == POLICY_REVIEW) {
            fprintf(origins, ",\"civic\":%d", arg);
            reaction_begin(*r, I(PTR(ai, 0x90), 0xd8));
        } else {
            enclosing_reaction();
        }
        if (k == NEXT_CIVIC)
            fprintf(origins, ",\"civic\":%d,\"choice\":%d", (int)r->R12, (int)r->Rsi);
        if (depth)
            fprintf(origins, ",\"parent_action\":%u", waiting[depth - 1].index);
        fputs("}\n", origins);
        return;
    }
    if (k != PATH_ADD && k != PATH_COPY && k != MOVES && k != ATTACKS && k != DAMAGE)
        origin(*r, s->name, k == DRAW ? a : NULL);
    if (k == DEAL) {
        // EnactWorkingDeal has validated the proposal. Observe the two
        // parties and ordered items before removing it from working deals.
        void *proposal = (void *)r->R14;
        fprintf(deals, "{\"event_index\":%u,\"owner\":%d,\"target\":%d,\"items\":[",
                index_, I(proposal, 4), I(proposal, 8));
        void **begin = PTR(proposal, 0x10), **end = PTR(proposal, 0x18);
        for (void **it = begin; it != end; it++) {
            void *item = *it;
            unsigned type = ((unsigned (*)(void *))PTR(PTR(item, 0), 0x70))(item);
            fprintf(deals, "%s{\"type\":\"%08x\",\"subtype\":\"%08x\",\"duration\":%d,"
                           "\"from\":%d,\"to\":%d", it == begin ? "" : ",", type,
                    I(item, 0x1c), I(item, 0x24), I(item, 0x28), I(item, 0x2c));
            // The common item parameter collection holds the value ID
            // (Great Work, city, captive or agreement target) and optional
            // fields such as the joint war type. Keep parent links too.
            fprintf(deals, ",\"id\":%d,\"parent\":%d,\"parameters\":", I(item, 0x10), I(item, 0x14));
            fields(deals, (char *)item + 0x30);
            if (type == 0xc03f9783 || type == 0x05eb0df7 || type == 0x89431d84)
                fprintf(deals, ",\"amount\":%d", I(item, 0x90));
            if (type == 0xc03f9783) {
                void *resource = ((void *(*)(void *))PTR(PTR(item, 0), 0x50))(item);
                fprintf(deals, ",\"resource\":%d", I(resource, 8));
            }
            fputc('}', deals);
        }
        fputs("]}\n", deals);
        return;
    }
    if (k == PATH_ADD) {
        // AddToOpen receives a node before the tie with existing entries
        // is broken. Keep this expensive probe local to the chosen action.
        void *parent = PTR(b, 0);
        fprintf(routes, "{\"action\":%u,\"from\":[%d,%d],\"add\":[%d,%d,%d,%d,%d,%d]}\n",
                inspect_action, parent ? (short)I(parent, 0x30) : -1,
                parent ? I(parent, 0x30) >> 16 : -1,
                (short)I(b, 0x30), I(b, 0x30) >> 16, I(b, 0x2c), I(b, 0x28),
                I(b, 0x1c), I(b, 0x18));
        return;
    }
    if (k == PATH_COPY) {
        // Pathfinder::Instance::CopyPath walks WorkingNode parents from
        // destination back to origin. Do not touch the synchronized trace.
        if (depth) {
            fprintf(routes, "{\"action\":%u,\"next_event\":%u,\"path\":[",
                    waiting[0].index, index_);
            unsigned n = 0;
            for (void *node = a; node; node = PTR(node, 0)) {
                if (++n > 8192)
                    ExitProcess(125);
                fprintf(routes, "%s[%d,%d,%d,%d,%d]", n == 1 ? "" : ",",
                        (short)I(node, 0x30), I(node, 0x30) >> 16, I(node, 0x2c),
                        I(node, 0x28), I(node, 0x1c));
            }
            fputs("]}\n", routes);
        }
        return;
    }
    if (k == DRAW) {
        // Keep event IDs stable. This call happens before the next event,
        // with the old seed and count still in the Random object.
        // GetNextBuyablePlot keeps the tied candidates in RDI at
        // the call to Random::Get. A wrong border can change path costs.
        if (routes && *(uintptr_t *)r->Rsp == (uintptr_t)core + 0x11c73b) {
            unsigned n = arg & 65535;
            if (n > 74 * 46)
                ExitProcess(126);
            fprintf(routes, "{\"next_event\":%u,\"border\":[", index_);
            for (unsigned i = 0; i < n; ++i)
                fprintf(routes, "%s%d", i ? "," : "", I((void *)r->Rdi, i * 4));
            fputs("]}\n", routes);
        }
        fprintf(draws, "%u %u %u %u %x %s\n", index_, (unsigned)I(a, 8), (unsigned)I(a, 12),
                arg & 65535, (unsigned)(*(uintptr_t *)r->Rsp - (uintptr_t)core),
                c ? (const char *)c : "");
        return;
    }
    row("action");
    fprintf(trace, ",\"name\":\"%s\"", s->name);
    if (k <= FINISH) {
        void *u = k == FINISH || k == DAMAGE ? a : b;
        fprintf(trace, ",\"owner\":%d,\"unit\":%d,\"before\":", I(u, 0x128), I(u, 0xb0));
        state(u);
        if (k == UNIT_OP || k == UNIT_CMD) {
            Request *req = c;
            void *handler = METHOD(a, k == UNIT_OP ? 0x80 : 0x70, void *, int)(a, req->id);
            fprintf(trace, ",\"hash\":\"%08x\"", handler ? I(handler, 12) : 0);
            if (k == UNIT_OP)
                fprintf(trace, ",\"mode\":%d,\"append\":%u,\"automation\":%u", mode, req->append,
                        req->automation);
            packet(req, k);
        }
        if (k == DAMAGE)
            fprintf(trace, ",\"damage\":%d", arg);
        if (depth >= 64)
            ExitProcess(114);
        unsigned char *pc = PTR((void *)r->Rsp, 0);
        waiting[depth++] = (Return){pc, *pc, r->Rsp + 8, I(u, 0x128), I(u, 0xb0), index_ - 1};
        patch(pc, 0xcc);
        if (inspect_action && index_ - 1 == inspect_action)
            patch(core + sites[0].rva, 0xcc);
    } else if (k <= CLEAR) {
        void *city = k >= BUILD ? PTR(a, 0x1e8) : b;
        if (city)
            fprintf(trace, ",\"owner\":%d,\"city\":%d", I(city, 0xd8), I(city, 0xa8));
        if (k <= BUILD)
            packet(k == BUILD ? b : k == CITY_CMD ? d : c, k);
        if (k == BUILD || k == REMOVE)
            fprintf(trace, ",\"mode\":%d,\"index\":%d", k == BUILD ? extra : arg,
                    k == BUILD ? mode : extra);
    } else if (k == PLAYER_OP) {
        fprintf(trace, ",\"owner\":%d,\"hash\":\"%08x\",\"directive\":%d,\"payload\":", (int)r->Rcx,
                I(b, 0), I(b, 4));
        fields(trace, (char *)b + 8);
    } else if (k == TURN) {
        fprintf(trace, ",\"owner\":%d", I(a, 0xd8));
    } else if (k == GAME) {
        fprintf(trace, ",\"owner\":%d,\"choice\":%d", arg, extra);
    } else if (k == SESSION || k == STATEMENT) {
        if (k == SESSION)
            fprintf(trace, ",\"owner\":%d,\"target\":%d,\"action_type\":%d", (int)r->Rcx, arg,
                    extra);
        else
            fprintf(trace, ",\"session\":%d,\"owner\":%d,\"selection\":%d", (int)r->Rcx, arg,
                    extra);
        if (s->rva != 0x183f60) {
            fputs(",\"payload\":", trace);
            fields(trace, d);
        }
    } else if (k == GOVERNOR) {
        fprintf(trace, ",\"owner\":%d", I(PTR(a, 0x70), 0xd8));
        if (s->rva == 0x2dd340) {
            if (b)
                fprintf(trace, ",\"choice\":%d", I(b, 4));
            if (c)
                fprintf(trace, ",\"city_owner\":%d,\"city\":%d", I(c, 0xd8), I(c, 0xa8));
        } else {
            fprintf(trace, ",\"choice\":%d", arg);
            if (s->rva == 0x2df340)
                fprintf(trace, ",\"promotion\":%d", extra);
        }
    } else {
        int owner = I(PTR(a, k == ENVOY ? 0x498 : 0x90), 0xd8);
        fprintf(trace, ",\"owner\":%d", owner);
        if (k == QUEUE) {
            int n = I(b, 0x30);
            if (n < 0 || n > 2048)
                ExitProcess(116);
            fprintf(trace, ",\"mode\":%d,\"queue\":[", extra);
            for (int i = 0; i < n; i++)
                fprintf(trace, "%s%d", i ? "," : "", I(PTR(b, 0x20), 4 * i));
            fputc(']', trace);
        } else {
            fprintf(trace, ",\"choice\":%d", arg);
            if ((k == CHOICE && s->rva != 0x2849f0) || s->rva == 0x2a1f90)
                fprintf(trace, ",\"arg\":%d", extra);
            else if (k == DIPLO)
                fprintf(trace, ",\"flag\":%u", extra & 255);
        }
    }
    fputs("}\n", trace);
}

static LONG CALLBACK debug_event(EXCEPTION_POINTERS *exception) {
    CONTEXT *r = exception->ContextRecord;
    DWORD code = exception->ExceptionRecord->ExceptionCode;
    if (code == EXCEPTION_SINGLE_STEP && rearm) {
        patch(rearm, 0xcc);
        rearm = NULL;
        r->EFlags &= ~0x100u;
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    if (code != EXCEPTION_BREAKPOINT)
        return EXCEPTION_CONTINUE_SEARCH;
    unsigned char *pc = exception->ExceptionRecord->ExceptionAddress;
    r->Rip = (uintptr_t)pc;
    if (nesting && reactions[nesting-1].pc == pc && reactions[nesting-1].stack == r->Rsp) {
        Return call = reactions[--nesting];
        fprintf(origins, "{\"event_index\":%u,\"name\":\"reaction_end\",\"scope\":%u,\"owner\":%d}\n",
                index_, call.index, call.owner);
        patch(pc, call.opcode);
        if (call.opcode != 0xcc)
            return EXCEPTION_CONTINUE_EXECUTION;
    }
    // Multiple callbacks share the same dispatcher return instruction. Step
    // past an inner return without consuming the enclosing callback.
    for (unsigned i = 0; i < nesting; i++) {
        if (reactions[i].pc == pc && reactions[i].opcode != 0xcc) {
            patch(pc, reactions[i].opcode);
            rearm = pc;
            r->EFlags |= 0x100;
            return EXCEPTION_CONTINUE_EXECUTION;
        }
    }
    if (depth && waiting[depth - 1].pc == pc && waiting[depth - 1].stack == r->Rsp) {
        Return result = waiting[--depth];
        if (inspect_action && result.index == inspect_action)
            patch(core + sites[0].rva, original[0]);
        patch(pc, result.opcode);
        row("result");
        fprintf(trace, ",\"action\":%u,\"after\":", result.index);
        void *u = lookup_unit(result.owner, result.id);
        if (u)
            state(u);
        else
            fputs("null", trace);
        fputs("}\n", trace);
        if (result.opcode != 0xcc)
            return EXCEPTION_CONTINUE_EXECUTION;
    }
    for (size_t i = 0; i < NSITES; i++) {
        if (pc != core + sites[i].rva)
            continue;
        patch(pc, original[i]);
        observe(sites + i, r);
        rearm = pc;
        r->EFlags |= 0x100;
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    return EXCEPTION_CONTINUE_SEARCH;
}

static void observe_start(void) {
    if (getenv("C6_ROUTES_THROUGH")) {
        if (getenv("C6_INSPECT_ACTION"))
            inspect_action = strtoul(getenv("C6_INSPECT_ACTION"), NULL, 10);
        routes = fopen("routes.jsonl", "wb");
        if (!routes)
            ExitProcess(114);
    }
    draws = fopen("draws.txt", "wb");
    deals = fopen("deals.jsonl", "wb");
    origins = fopen("origins.jsonl", "wb");
    if (!draws || !deals || !origins)
        ExitProcess(114);
    if (!AddVectoredExceptionHandler(1, debug_event))
        ExitProcess(113);
    for (size_t i = 0; i < NSITES; i++) {
        if (sites[i].kind == PATH_COPY && !routes)
            continue;
        unsigned char *pc = core + sites[i].rva;
        original[i] = *pc;
        if (sites[i].kind == PATH_ADD)
            continue;
        patch(pc, 0xcc);
    }
}
