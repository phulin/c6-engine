typedef uintptr_t Stream[5];

static void open_stream(Stream out, size_t size) {
    CALL(0x9a9f20, void *, void *, void *, size_t)(out, core + 0xb60c10, size);
}
static void close_stream(Stream out) { CALL(0x9919e0, void, void *)(out + 1); }
static void hex_data(FILE *file, const unsigned char *p, size_t n) {
    const char *digits = "0123456789abcdef";
    char buf[2048];
    while (n) {
        size_t m = n > 1024 ? 1024 : n;
        for (size_t i = 0; i < m; i++, p++) {
            buf[i * 2] = digits[*p >> 4];
            buf[i * 2 + 1] = digits[*p & 15];
        }
        fwrite(buf, 2, m, file);
        n -= m;
    }
}
static void fields(FILE *file, void *params) {
    if (!params) {
        fputs("null", file);
        return;
    }
    Stream out;
    open_stream(out, 256);
    CALL(0x9a5140, void *, void *, void *)(out, params);
    fputc('"', file);
    hex_data(file, (void *)out[1], out[2]);
    fputc('"', file);
    close_stream(out);
}
static int notify(void *self, int player, int other, void *params) {
    (void)self;
    if (trace) {
        row("notification");
        fprintf(trace, ",\"player\":%d,\"other\":%d,\"payload\":", player, other);
        fields(trace, params);
        fputs("}\n", trace);
    }
    return 0;
}
