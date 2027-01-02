#pragma once
#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>

// Synchronous, off the main thread. The host keeps its single CAMetalLayer
// alive for the process lifetime after successful startup.
// Input is immutable UTF-8 JSON borrowed only for the call. Only import may
// introduce paths, from the user's local selections.
// Copy each non-null NUL-terminated JSON reply and give the original pointer
// back to extents_release exactly once. Never modify it or use free().
#define EXTENTS_REQUEST_LIMIT 32768
#define EXTENTS_IMPORT_LIMIT 4194304
#define EXTENTS_IMPORT_COUNT 10000
char * _Nullable extents_start(void * _Nonnull layer, uint32_t width, uint32_t height);
char * _Nullable extents_request(const uint8_t * _Nonnull bytes, size_t len);
char * _Nullable extents_import(const uint8_t * _Nonnull bytes, size_t len, bool recursive);
void extents_release(char * _Nonnull reply);

// Same borrowing and single-release rules as above. Only the ordinary reply
// contains application data. Diagnostics consume the three scalar fields.
// sequence is a per-process call number, never a photo ID or edit token.
typedef struct {
    char * _Nullable reply;
    uint64_t sequence;
    uint64_t elapsed_ns;
    uint8_t outcome;
} ExtentsTimedReply;

#define EXTENTS_OK 0
#define EXTENTS_FAILED 1
#define EXTENTS_INVALID 2
#define EXTENTS_IO 3
#define EXTENTS_SIDECAR 4
#define EXTENTS_INTERNAL 5
ExtentsTimedReply extents_timed_request(const uint8_t * _Nonnull bytes, size_t len, uint64_t sequence);
ExtentsTimedReply extents_timed_import(const uint8_t * _Nonnull bytes, size_t len, bool recursive, uint64_t sequence);
