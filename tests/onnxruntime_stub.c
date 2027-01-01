// A stand-in ONNX Runtime: only the entry points `generate --model` calls, at their positions in the
// C `OrtApi` table. A model file that starts with "bad" is rejected. STUB_VERSION overrides the
// reported version, and STUB_READY names a file to create before pausing inside CreateSession.
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

typedef struct { const char *message; } Status;
static int live;

static const char *error_message(const Status *status) { return status->message; }
static Status *create_env(int level, const char *name, void **env) {
    (void)level;
    if (strcmp(name, "default") != 0) return NULL;
    *env = (void *)1;
    live++;
    return NULL;
}
static Status *create_session_options(void **options) { *options = (void *)2; live++; return NULL; }
static Status *set_device_policy(void *options, int policy) { (void)options; (void)policy; return NULL; }
static Status *create_session(const void *env, const char *path, const void *options, void **session) {
    static Status rejected = {"stub rejected the model"};
    char head[3] = {0};
    FILE *model = fopen(path, "rb");
    size_t count = model ? fread(head, 1, sizeof head, model) : 0;
    if (model) fclose(model);
    if (env != (void *)1 || options != (void *)2) return NULL;
    const char *ready = getenv("STUB_READY");
    if (ready) {
        FILE *marker = fopen(ready, "w");
        if (marker) fclose(marker);
        sleep(1);
    }
    if (count == sizeof head && memcmp(head, "bad", sizeof head) == 0) return &rejected;
    *session = (void *)3;
    live++;
    return NULL;
}
static void release(void *object) { (void)object; live--; }
static void release_status(void *status) { (void)status; }

static void *api[306];
static const void *get_api(uint32_t version) {
    if (version != 28) return NULL;
    api[2] = (void *)error_message;
    api[3] = (void *)create_env;
    api[7] = (void *)create_session;
    api[10] = (void *)create_session_options;
    api[92] = (void *)release;
    api[93] = (void *)release_status;
    api[95] = (void *)release;
    api[100] = (void *)release;
    api[305] = (void *)set_device_policy;
    return api;
}
static const char *get_version(void) {
    const char *version = getenv("STUB_VERSION");
    return version ? version : "1.28.0";
}

static struct {
    const void *(*get_api)(uint32_t);
    const char *(*get_version)(void);
} base = {get_api, get_version};

__attribute__((visibility("default"))) const void *OrtGetApiBase(void) { return &base; }

// Every object handed out must have been released by the time the process ends.
__attribute__((destructor)) static void check_released(void) {
    if (live != 0) fprintf(stderr, "stub: %d objects were not released\n", live);
}
