#include "players.h"
// Stable zlib gzip API exported by MinGW's zlib1.dll.
typedef struct gzFile_s *gzFile;
__declspec(dllimport) gzFile gzopen(const char *, const char *);
__declspec(dllimport) int gzread(gzFile, void *, unsigned);
__declspec(dllimport) int gzwrite(gzFile, const void *, unsigned);
__declspec(dllimport) int gzclose(gzFile);

static int six_load(void *context) {
    setup(0);
    gzFile f = gzopen("six.bin.gz", "rb");
    if (!f)
        return 100;
    size_t n = 0, capacity = 16 * 1024 * 1024;
    void *bytes = malloc(capacity);
    if (!bytes)
        return 101;
    for (;;) {
        if (n == capacity) {
            capacity *= 2;
            void *next = realloc(bytes, capacity);
            if (!next)
                return 101;
            bytes = next;
        }
        int count = gzread(f, (char *)bytes + n, (unsigned)(capacity - n));
        if (count < 0)
            return 101;
        if (!count)
            break;
        n += count;
    }
    if (gzclose(f) || !n)
        return 101;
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
