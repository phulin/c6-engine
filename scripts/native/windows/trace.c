/* Windows x64 XP2 FinalRelease only. The bootstrap checks the host, DLL,
 * dependencies and content. The launcher checks the opening stream. */
#include "services/service_fixture.h"
#include "save/save_probe.h"
#include <limits.h>
#include <stdint.h>
#include <stdlib.h>

static unsigned char *core;
static FILE *trace;
static unsigned index_, steps;

#define PTR(p, o) (*(void **)((unsigned char *)(p) + (o)))
#define I(p, o) (*(int *)((unsigned char *)(p) + (o)))
#define B(p, o) (*((unsigned char *)(p) + (o)))
#define CALL(o, ret, ...) ((ret (*)(__VA_ARGS__))(core + (o)))
#define METHOD(p, o, ret, ...) ((ret (*)(void *, __VA_ARGS__))PTR(PTR(p, 0), o))

static void row(const char *kind) {
    fprintf(trace, "{\"event_index\":%u,\"kind\":\"%s\",\"step\":%u,\"turn\":%d", index_++, kind,
            steps, I(PTR(core, 0xb8aa68), 0xc0));
}
static int disabled(void *self, ...) {
    (void)self;
    return 0;
}
static void *unavailable_service(void *self, ...) {
    (void)self;
    return NULL;
}
#include "record.h"
static int event(void *self, unsigned hash, void *params) {
    (void)self;
    if (trace) {
        row("event");
        fprintf(trace, ",\"hash\":\"%08x\",\"payload\":", hash);
        fields(trace, params);
        fputs("}\n", trace);
    }
    return -1; // no UI subscribers
}
static void log_event(const wchar_t *name, const char *line, unsigned length) {
    fprintf(stderr, "%ls: %.*s\n", name, (int)length, line);
}
__declspec(dllexport) void *EXP_GetLogEventCallback(void) { return log_event; }

static void state(void *u) {
    fprintf(trace,
            "{\"owner\":%d,\"id\":%d,\"type\":%d,\"x\":%d,\"y\":%d,"
            "\"damage\":%d,\"fortify\":%d,\"moves\":%d,\"attacks\":%d,"
            "\"activity\":\"%08x\",\"queue\":%d,\"front\":%d,\"embarked\":%d,"
            "\"max_moves\":%d,\"max_attacks\":%d}",
            I(u, 0x128), I(u, 0xb0), I(u, 0xc8), I(u, 0xf8), I(u, 0xfc), I(u, 0x4c0), I(u, 0x4d8),
            I(u, 0x4f0), I(u, 0x508), I(u, 0x288), I(u, 0xce8),
            I(u, 0xce8) ? I(PTR(u, 0xcd8), 0) : -1, B(u, 0x2b8), CALL(0x3a3a00, int, void *)(u),
            CALL(0x3a3b20, int, void *)(u));
}

// The native null-parameter request constructors initialize these fields.
// The two final bytes are in-memory flags omitted from the network body.
typedef struct {
    int id, secondary;
    void *parameters, *control;
    unsigned flags, reserved;
    unsigned char append, automation;
} Request;
_Static_assert(sizeof(Request) == 40, "XP2 request");

#include "six.h"
#include "new_game.h"

int __wrap_bootstrap_save_probe(HMODULE image, void *context, const wchar_t *path) {
    (void)path;
    core = (void *)image;
    if (!bootstrap_service_fixture_prepare_original_sessionless_network((HMODULE)0x140000000ULL))
        return 90;
    void *engine = PTR(core, 0xb8aa80);
    uintptr_t *slots = PTR(engine, 0);
    slots[38] = (uintptr_t)disabled;
    slots[20] = (uintptr_t)event;
    slots[29] = slots[30] = (uintptr_t)disabled;
    uintptr_t scripts = slots[2];
    // A GameCore stream does not include the app mod loader. Keep scripts
    // detached for Load only, then recache the original script provider.
    slots[2] = (uintptr_t)unavailable_service;
    slots[12] = (uintptr_t)disabled;
    slots[36] = (uintptr_t)disabled;
    slots[45] = (uintptr_t)allowance;
    slots[4] = slots[5] = (uintptr_t)unavailable_service; // no achievements or game summary store
    slots[14] = (uintptr_t)broadcast;
    slots[15] = slots[17] = slots[21] = (uintptr_t)disabled;
    slots[25] = slots[24] = (uintptr_t)notify;
    void *logs = PTR(core, 0xb8aa90);
    PTR(PTR(logs, 0), 0x50) = unavailable_service;
    slots[6] = (uintptr_t)disabled;                    // single-threaded, no script lock
    PTR(PTR(PTR(core, 0xb8aa90), 0), 0x18) = disabled; // path logging off
    METHOD(context, 0x60, void, void *)(context, engine);
    int result = 0;
    if (!getenv("C6_NEW_SEED")) result = six_load(context);
    fflush(stdout);
    if (result)
        ExitProcess(result);
    slots[2] = scripts;
    METHOD(context, 0x60, void, void *)(context, engine);
    if (getenv("C6_NEW_SEED")) new_game(context, engine);
    trace = fopen("native.jsonl", "wb");
    if (!trace)
        ExitProcess(93);
    setvbuf(trace, NULL, _IOFBF, 1 << 20);
    six_play(context);
    return 99;
}
