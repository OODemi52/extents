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
