#include "players.h"
static int six_load(void *context) {
    setup();
    FILE *f = fopen("six.bin", "rb");
    if (!f)
        return 100;
    fseek(f, 0, SEEK_END);
    size_t n = ftell(f);
    rewind(f);
    void *bytes = malloc(n);
    if (!bytes || fread(bytes, 1, n, f) != n)
        return 101;
    fclose(f);
    uintptr_t stream[5];
    CALL(0x9a9ec0, void *, void *, void *, size_t)(stream, bytes, n);
    int result = CALL(0x5906e0, int, void *, void *)(context, stream);
    fprintf(stderr, "SIX LOADED %d %llu/%llu\n", result, stream[2], stream[3]);
    free(bytes);
    if (result || stream[2] != stream[3])
        return 102;
    return 0;
}

#include "observe.h"
#include "frames.h"
// Execute native jobs in list order on the controller thread.
static void *jobs[65][4096];
static int count[65];

__declspec(dllexport) void EXP_JobManager_PushJobOntoList(uintptr_t handle, void *job, void *set,
                                                          void *id) {
    if (handle > 64 || !handle || count[handle] >= 4096)
        ExitProcess(107);
    PTR(job, 0x10) = set;
    memcpy((char *)job + 0x18, id, 16);
    jobs[handle][count[handle]++] = job;
}
__declspec(dllexport) void EXP_JobManager_SpawnList(uintptr_t handle) {
    if (handle > 64 || !handle)
        ExitProcess(108);
    for (int i = 0; i < count[handle]; i++) {
        void *job = jobs[handle][i];
        PTR(job, 8) = PTR(job, 0x10) = NULL;
        METHOD(job, 8, void, int)(job, 0);
    }
    count[handle] = 0;
}

// In-memory telemetry queue, no consumer/network.
__declspec(dllexport) void *EXP_GetTelemetryEventSystem(void) {
    static unsigned char sink[0x806280];
    return sink;
}

static int broadcast(void *self, uintptr_t *out) {
    (void)self;
    uintptr_t in[5];
    CALL(0x9a9ec0, void *, void *, uintptr_t, uintptr_t)(in, out[1], out[2]);
    CALL(0x373e0, void, int, void *)(1000, in);
    return 0;
}
