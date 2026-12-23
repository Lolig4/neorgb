/* SPDX-License-Identifier: GPL-2.0-or-later
 *
 * Plain C interface to the OpenRGB device drivers (openrgb), used by the Rust wrapper.
 *
 * Rules:
 *  - No C++ exception ever crosses this boundary. Every function returns an ORGB_* status
 *    (or NULL for string results) and stores a message retrievable with orgb_last_error()
 *    (per thread).
 *  - OpenRGB is a process-wide singleton: orgb_init() may succeed once per process.
 *  - Functions that address a device take an orgb_dev from orgb_devices(). They check, under
 *    the device-list lock, that the handle still names a live device and return
 *    ORGB_ERR_STALE otherwise; they never touch freed memory.
 *  - Strings returned as char* are malloc'd and must be released with orgb_free().
 */
#ifndef ORGB_H
#define ORGB_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum
{
    ORGB_OK                 = 0,
    ORGB_ERR_NOT_INIT       = 1,    /* orgb_init() not called, or already shut down */
    ORGB_ERR_ALREADY_INIT   = 2,    /* orgb_init() called twice                     */
    ORGB_ERR_INVALID_ARG    = 3,    /* NULL pointer, bad UTF-8/JSON, ...            */
    ORGB_ERR_STALE          = 4,    /* device handle no longer valid                */
    ORGB_ERR_RANGE          = 5,    /* zone/led/mode/size out of range              */
    ORGB_ERR_UNSUPPORTED    = 6,    /* e.g. zone not resizable, no direct mode      */
    ORGB_ERR_INTERNAL       = 7     /* exception inside OpenRGB (message set)       */
};

typedef struct
{
    uint32_t index;     /* position in the device list when the handle was made */
    uint64_t serial;    /* never reused within a process; identifies the device */
} orgb_dev;

const char* orgb_last_error(void);
void        orgb_free(char* s);

/* Lifetime. config_dir is created if missing and must not be OpenRGB's own directory unless
 * that is wanted: settings, profiles and logs go there. log_level: -1 = default (3, info),
 * otherwise 0 (fatal) .. 6 (trace). Does not detect anything. */
int         orgb_init(const char* config_dir, int log_level, int log_to_console);
/* Waits for detection, deletes all controllers and I2C buses. orgb_init() fails afterwards. */
int         orgb_shutdown(void);

/* Settings (the OpenRGB.json sections). set: replace the section with the JSON object text.
 * Not written to disk unless orgb_save_settings() is called (OpenRGB itself writes the
 * "Detectors" section when it starts detection). get returns "{}" if the section is empty. */
int         orgb_set_settings(const char* key, const char* json);
char*       orgb_get_settings(const char* key);
int         orgb_save_settings(void);

/* Hooks that lock a device around a command and its answer. The path is that of the device's HID
 * node as OpenRGB knows it ("/dev/hidraw5"). acquire waits until nobody else uses the device;
 * release gives it back. A thread that holds the lock does not call acquire again until it has
 * released. Both NULL (the default): no locking. Set once, before orgb_init(); the hooks run on
 * OpenRGB's threads, may block, and must not call this library. */
typedef void (*orgb_lock_fn)(const char* path);
int         orgb_set_device_lock(orgb_lock_fn acquire, orgb_lock_fn release);

/* Detectors compiled in, one line per name: "<kind>\t<default 0|1>\t<enabled 0|1>\t<name>\n".
 * kind is hid, hid_wrapped, i2c, i2c_dram, i2c_pci, usb_serial, other or dynamic. */
char*       orgb_detectors(void);   /* usable before orgb_init(); enabled == default then */
/* Sets "Detectors"."detectors"[name] (in memory). Unknown names are rejected (ORGB_ERR_RANGE). */
/* Writes the udev rules for all compiled-in USB and I2C devices to stdout. */
int orgb_print_udev_rules(void);
char* orgb_udev_rules(void);

int         orgb_set_detector_enabled(const char* name, int enabled);
/* Sets every compiled-in detector to disabled (in memory). */
int         orgb_disable_all_detectors(void);

/* Runs detection on OpenRGB's background thread and waits for it (bounded by OpenRGB at
 * 60 s). Deletes devices found earlier: invalidates all handles. */
int         orgb_detect(void);

/* Snapshot of all devices as text, one block per device:
 *   device\t<index>\t<serial>
 *   name|vendor|description|version|serial|location|display_name\t<text>
 *   type\t<int>\t<name>      flags\t<u32>      active_mode\t<int>
 *   zone\t<idx>\t<name>\t<type>\t<leds>\t<min>\t<max>\t<start>\t<flags>\t<mat_h>\t<mat_w>
 *        \t<matrix cells: LED index per cell, row by row, "-" for none; empty without a map>
 *   led\t<idx>\t<name>\t<color 0x00BBGGRR>
 *   mode\t<idx>\t<name>\t<flags>\t<color_mode>\t<speed_min>\t<speed_max>\t<speed>
 *        \t<bright_min>\t<bright_max>\t<bright>\t<direction>\t<colors_min>\t<colors_max>
 *        \t<comma separated colors>
 *   zone_mode\t<the same for a mode a zone can run on its own>\t<zone>
 *   end
 * Tabs and newlines inside names are replaced by spaces. */
char*       orgb_devices(void);

/* Modes. */
int         orgb_set_active_mode(orgb_dev d, uint32_t mode);       /* does not send */
/* A value of -1 leaves a parameter alone. colors may be NULL (n == 0). Does not send. */
int         orgb_set_mode_params(orgb_dev d, uint32_t mode, int64_t speed, int64_t brightness,
                                 int64_t direction, int64_t color_mode,
                                 const uint32_t* colors, size_t n);
int         orgb_update_mode(orgb_dev d);                          /* queue send, returns */
/* Runs a mode on one zone (zone >= 0, with the index of one of its zone_modes; sent before this
 * returns) or on the whole device (zone -1, queued; no zone keeps a mode of its own). */
int         orgb_run_mode(orgb_dev d, int64_t zone, uint32_t mode, int64_t speed, int64_t brightness,
                          int64_t direction, const uint32_t* colors, size_t n);
/* Whether a mode runs that follows the sound, which wants to know how loud it is (0 to 100). */
int         orgb_uses_sound(orgb_dev d, int *uses);
int         orgb_set_sound_level(orgb_dev d, uint32_t percent);
int         orgb_set_custom_mode(orgb_dev d);                      /* Direct/Custom/Static + send */

/* Colours are 0x00BBGGRR. None of these send; call orgb_update_leds(). */
int         orgb_set_all_colors(orgb_dev d, uint32_t color);
int         orgb_set_zone_color(orgb_dev d, uint32_t zone, uint32_t color);
int         orgb_set_led_color(orgb_dev d, uint32_t led, uint32_t color);
int         orgb_set_colors(orgb_dev d, const uint32_t* colors, size_t n);               /* device order */
int         orgb_set_zone_colors(orgb_dev d, uint32_t zone, const uint32_t* colors, size_t n);

/* Queues the colour update on the device thread and returns. */
int         orgb_update_leds(orgb_dev d);
/* Blocks until the device thread has nothing queued (OpenRGB bounds this at 60 s). Holds the
 * device-list lock meanwhile, so detection/hotplug registration waits too. */
int         orgb_wait_update(orgb_dev d);
/* 1 while the device thread has something queued or is writing, else 0. Setting colours
 * would block until it is done. */
int         orgb_updating(orgb_dev d, int *updating);

/* Charge in percent, -1 for a device without a battery or while it is not known. */
int         orgb_battery(orgb_dev d, int *percent, int *charging);
/* Whether the device is known to be switched off, asleep or out of reach. */
int         orgb_away(orgb_dev d, int *away);

int         orgb_resize_zone(orgb_dev d, uint32_t zone, uint32_t new_size);

#ifdef __cplusplus
}
#endif
#endif
