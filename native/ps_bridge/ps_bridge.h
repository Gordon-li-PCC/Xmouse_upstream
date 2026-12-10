#pragma once
#include <stddef.h>
#include <stdint.h>
#ifdef _WIN32
#define XSP_API __declspec(dllexport)
#else
#define XSP_API
#endif
#ifdef __cplusplus
extern "C" {
#endif
/* ABI 1. All pointers are borrowed for the duration of the call only.
 * Event callbacks may arrive on any core thread. Never destroy the engine in
 * a callback. All calls except cancel are serialized by the Rust worker. */
typedef struct XspPsCallbacks {
    uint32_t abi;
    uint32_t size;
    void *user;
    void (*event)(void *, uint32_t kind, int32_t code,
                  const uint8_t *a, size_t an, const uint8_t *b, size_t bn);
    int32_t (*save)(void *, const uint8_t *, size_t);
    int32_t (*video)(void *, const uint8_t *header, size_t hn,
                    const uint8_t *frame, size_t fn, uint32_t flags);
    int32_t (*audio)(void *, const uint8_t *, size_t, uint32_t channels,
                    uint32_t rate, uint32_t raw_pcm, uint32_t frame_size);
} XspPsCallbacks;
typedef struct XspPsPad {
    uint32_t buttons;
    int16_t lx, ly, rx, ry;
    uint8_t lt, rt;
} XspPsPad;
/* Events: 1 status; 2 error; 3 account (name,id); 4 approval (url,code);
 * 5 session state; 6 session ended; 7 console login PIN needed; 8 PSN hosts.
 * create restores encrypted data supplied as plaintext by the Rust store.
 * A save callback must encrypt and atomically replace its file before return. */
XSP_API uint32_t xsp_ps_abi(void);
XSP_API void *xsp_ps_create(const XspPsCallbacks *, const uint8_t *, size_t,
                          const char *cache_directory);
XSP_API void xsp_ps_destroy(void *);
XSP_API void xsp_ps_cancel(void *);
/* Called before enqueueing an operation, so cancellation cannot be lost
 * between enqueue and the worker beginning a blocking core call. */
XSP_API void xsp_ps_reset_cancel(void *);
XSP_API int32_t xsp_ps_login(void *, const char *correlation_uuid);
XSP_API int32_t xsp_ps_logout(void *);
XSP_API int32_t xsp_ps_account_hosts(void *, uint32_t generation);
XSP_API int32_t xsp_ps_pair(void *, const char *address, uint32_t generation,
                          const char *pin);
XSP_API int32_t xsp_ps_start(void *, const char *hardware_id, const char *address,
                           uint32_t bitrate_kbps);
XSP_API void xsp_ps_stop(void *);
XSP_API int32_t xsp_ps_send(void *, const XspPsPad *);
XSP_API int32_t xsp_ps_login_pin(void *, const char *);
XSP_API void xsp_ps_recover_video(void *);
XSP_API void xsp_ps_video_presented(void *);
#ifdef __cplusplus
}
#endif
