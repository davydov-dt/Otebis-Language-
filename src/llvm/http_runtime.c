/* Native, opt-in Otebis HTTP runtime. The compiler does not execute requests. */
#include <curl/curl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if LIBCURL_VERSION_NUM < 0x075500
#error "Otebis pozovi requires libcurl >= 7.85.0"
#endif

#define BODY_LIMIT ((size_t)1048576)
struct body { char *bytes; size_t len, cap; int too_large, alloc_failed; };

static char *error_text(const char *text, int *success) {
    *success = 0;
    size_t size = strlen(text) + 1;
    char *result = malloc(size);
    if (result) memcpy(result, text, size);
    /* NULL means even the error message could not be allocated. */
    return result;
}

static size_t receive_body(char *ptr, size_t size, size_t count, void *userdata) {
    struct body *b = userdata;
    if (size && count > SIZE_MAX / size) { b->too_large = 1; return 0; }
    size_t n = size * count;
    if (n > BODY_LIMIT - b->len) { b->too_large = 1; return 0; }
    size_t needed = b->len + n + 1;
    if (needed > b->cap) {
        size_t cap = b->cap ? b->cap : 4096;
        while (cap < needed) { cap *= 2; if (cap > BODY_LIMIT + 1) cap = BODY_LIMIT + 1; }
        char *replacement = realloc(b->bytes, cap);
        if (!replacement) { b->alloc_failed = 1; return 0; }
        b->bytes = replacement; b->cap = cap;
    }
    memcpy(b->bytes + b->len, ptr, n);
    b->len += n; b->bytes[b->len] = '\0';
    return n;
}

/* Otebis String is NUL-free UTF-8; reject binary, overlong and surrogate encodings. */
static int valid_text(const unsigned char *p, size_t n) {
    size_t i = 0;
    while (i < n) {
        unsigned char c = p[i++];
        if (c == 0) return 0;
        if (c < 0x80) continue;
        size_t tail;
        unsigned char lo = 0x80, hi = 0xBF;
        if (c >= 0xC2 && c <= 0xDF) tail = 1;
        else if (c >= 0xE0 && c <= 0xEF) { tail = 2; if (c == 0xE0) lo = 0xA0; if (c == 0xED) hi = 0x9F; }
        else if (c >= 0xF0 && c <= 0xF4) { tail = 3; if (c == 0xF0) lo = 0x90; if (c == 0xF4) hi = 0x8F; }
        else return 0;
        if (tail > n - i || p[i] < lo || p[i] > hi) return 0;
        ++i;
        while (--tail) { if (p[i] < 0x80 || p[i] > 0xBF) return 0; ++i; }
    }
    return 1;
}

/* Returned pointer owns the active Result<String,String> payload. All error strings
 * omit the requested URL, headers, body and credentials. */
char *ot_http_get(const char *method, const char *url, int *success) {
    *success = 0;
    if (strcmp(method, "GET") != 0) return error_text("pozovi: only GET is supported", success);
    if (strncmp(url, "http://", 7) && strncmp(url, "https://", 8))
        return error_text("pozovi: URL must use http:// or https://", success);
    if (curl_global_init(CURL_GLOBAL_DEFAULT) != CURLE_OK) return error_text("pozovi: HTTP initialization failed", success);
    CURL *curl = curl_easy_init();
    if (!curl) { curl_global_cleanup(); return error_text("pozovi: HTTP initialization failed", success); }
    struct body body = {0};
    CURLcode code = CURLE_OK;
    long status = 0;
    /* Check every option. No implicit proxy, credentials, netrc, redirects or
     * insecure TLS. Requests are synchronous; use finite connect/total timeouts. */
#define SET(option, value) do { code = curl_easy_setopt(curl, option, value); if (code != CURLE_OK) goto done; } while (0)
    SET(CURLOPT_URL, url);
    SET(CURLOPT_PROTOCOLS_STR, "http,https");
    SET(CURLOPT_HTTPGET, 1L);
    SET(CURLOPT_FOLLOWLOCATION, 0L);
    SET(CURLOPT_DISALLOW_USERNAME_IN_URL, 1L);
    SET(CURLOPT_NETRC, (long)CURL_NETRC_IGNORED);
    SET(CURLOPT_PROXY, "");
    SET(CURLOPT_SSL_VERIFYPEER, 1L);
    SET(CURLOPT_SSL_VERIFYHOST, 2L);
    SET(CURLOPT_CONNECTTIMEOUT_MS, 2000L);
    SET(CURLOPT_TIMEOUT_MS, 5000L);
    SET(CURLOPT_NOSIGNAL, 1L);
    SET(CURLOPT_MAXFILESIZE_LARGE, (curl_off_t)BODY_LIMIT);
    SET(CURLOPT_WRITEFUNCTION, receive_body);
    SET(CURLOPT_WRITEDATA, &body);
    code = curl_easy_perform(curl);
    if (code == CURLE_OK) code = curl_easy_getinfo(curl, CURLINFO_RESPONSE_CODE, &status);
done:
#undef SET
    curl_easy_cleanup(curl);
    curl_global_cleanup();
    const char *error = NULL;
    char status_text[64];
    if (body.too_large || code == CURLE_FILESIZE_EXCEEDED) error = "pozovi: response exceeds 1 MiB";
    else if (body.alloc_failed || code == CURLE_OUT_OF_MEMORY) error = "pozovi: response allocation failed";
    else if (code == CURLE_OPERATION_TIMEDOUT) error = "pozovi: request timed out";
    else if (code != CURLE_OK) error = "pozovi: HTTP transport failed";
    else if (status < 200 || status >= 300) {
        snprintf(status_text, sizeof status_text, "pozovi: HTTP status %ld", status);
        error = status_text;
    } else if (body.len && !valid_text((const unsigned char *)body.bytes, body.len)) error = "pozovi: response is not NUL-free UTF-8 text";
    if (error) { free(body.bytes); return error_text(error, success); }
    if (!body.bytes) {
        body.bytes = malloc(1);
        if (!body.bytes) return error_text("pozovi: response allocation failed", success);
        body.bytes[0] = '\0';
    }
    *success = 1;
    return body.bytes;
}
