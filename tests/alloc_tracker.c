/* GNU linker wrappers for native Otebis allocator accounting in test binaries. */
#include <stdio.h>
#include <stdlib.h>
#include <stddef.h>
static void *owners[16384];
static size_t live, allocations;
void *__real_malloc(size_t size);
void *__real_realloc(void *ptr,size_t size);
void __real_free(void *ptr);
static void fail(const char *msg) { fprintf(stderr, "allocation accounting: %s\n", msg); _Exit(1); }
static void *track(void *ptr) {
    if (!ptr) return NULL;
    for (size_t i = 0; i < sizeof owners / sizeof owners[0]; ++i) {
        if (!owners[i]) { owners[i] = ptr; ++live; ++allocations; return ptr; }
    }
    fail("tracker capacity exceeded"); return NULL;
}
void *__wrap_malloc(size_t size) { return track(__real_malloc(size)); }
void *__wrap_realloc(void *ptr,size_t size) {
    if (!size) fail("zero-sized realloc is outside the tested runtime contract");
    if (!ptr) return track(__real_realloc(NULL,size));
    for (size_t i = 0; i < sizeof owners / sizeof owners[0]; ++i) {
        if (owners[i] == ptr) {
            void *next=__real_realloc(ptr,size);
            if (next) owners[i]=next;
            return next;
        }
    }
    fail("realloc of untracked allocation"); return NULL;
}
void __wrap_free(void *ptr) {
    if (!ptr) return;
    for (size_t i = 0; i < sizeof owners / sizeof owners[0]; ++i) {
        if (owners[i] == ptr) { owners[i] = NULL; --live; __real_free(ptr); return; }
    }
    fail("free of untracked or already freed allocation");
}
__attribute__((destructor)) static void verify(void) {
    if (live) fail("live allocations at normal process exit");
    if (!allocations) fail("no allocations observed; test did not exercise the allocator");
    fprintf(stderr, "allocation accounting: %zu allocations, zero live at exit\n", allocations);
}
