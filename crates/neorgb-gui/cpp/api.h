// The Rust side (src/ffi.rs).  Strings are UTF-8; what comes back as char* is freed with neorgb_free.
#pragma once
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NeoCore NeoCore;
typedef struct NeoUpdater NeoUpdater;

enum { NEO_EV_STORE, NEO_EV_STATE, NEO_EV_FRAME, NEO_EV_HISTORY, NEO_EV_MUTATED, NEO_EV_TOAST };
typedef void (*NeoEventFn)(void *ctx, int kind, const char *a, const char *b);

void neorgb_free(char *);
NeoCore *neorgb_core_new(const char *forced, const char *saved, int system_german);
void neorgb_core_free(NeoCore *);
char *neorgb_request(NeoCore *, const char *method, const char *params_json, const char *tag);
int neorgb_pending(NeoCore *, const char *tag);
void neorgb_reset(NeoCore *);
void neorgb_feed(NeoCore *, const char *data, size_t len, NeoEventFn cb, void *ctx);
double neorgb_uptime(NeoCore *);
char *neorgb_translate(NeoCore *, const char *text);
char *neorgb_language(NeoCore *);
int neorgb_language_chosen(NeoCore *);
int neorgb_set_language(NeoCore *, const char *id);  // bit 0 valid, 1 save, 2 changed
char *neorgb_languages_json(void);
char *neorgb_key_names_json(void);  // Linux key code -> what it types
char *neorgb_version(void);
char *neorgb_socket_path(void);
char *neorgb_gui_socket_path(void);
char *neorgb_tray_status(int connected, const char *mode);
char *neorgb_tray_batteries(const char *state, const char *lang);  // lines, newline separated
char *neorgb_tray_power(int connected, const char *mode);
int neorgb_tray_power_stops(int connected, const char *mode);
NeoUpdater *neorgb_updater_new(void);
void neorgb_updater_free(NeoUpdater *);
int neorgb_updater_check(NeoUpdater *, NeoCore *, int connected);  // bit 0 restart, bit 1 service outdated
int neorgb_service_outdated(NeoCore *);
void neorgb_updater_accept(NeoUpdater *);
void neorgb_exec_self(void);
char *neorgb_daemon_path(void);

#ifdef __cplusplus
}
#endif
