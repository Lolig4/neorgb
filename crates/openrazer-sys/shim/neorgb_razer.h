/* SPDX-License-Identifier: GPL-3.0-or-later */
/* What the Rust crate sees of the C side: probe a driver for a device, read and write its files. */
#ifndef NEORGB_RAZER_H
#define NEORGB_RAZER_H

#include <stddef.h>
#include <stdint.h>
#include <sys/types.h>

/* Called for every control transfer a driver makes.  `ctx` is the pointer given to
 * neorgb_razer_bind().  Returns the number of bytes transferred or a negative errno. */
typedef int (*neorgb_xfer_fn)(void *ctx, uint8_t request_type, uint8_t request, uint16_t value,
                              uint16_t index, uint8_t *data, uint16_t size);
void neorgb_razer_set_xfer(neorgb_xfer_fn fn);
/* Two request types that are no control transfer (type bits 3, "reserved"), for drivers that use
 * the interrupt endpoints through hid_hw_output_report() and raw_event (the BlackShark):
 * OUTPUT writes `data` (report number first) to the interrupt OUT endpoint, INPUT waits up to
 * `value` ms for one input report and returns its length, 0 if none came.  `index` is not the
 * interface number but its protocol, with the subclass in the high byte. */
#define NEORGB_XFER_OUTPUT 0x61
#define NEORGB_XFER_INPUT 0xE1

/* 100 = delays as the driver asks (default); lower values are for tests */
void neorgb_razer_set_delay_percent(unsigned int percent);

/* The driver files that were compiled in, and their id tables. */
int neorgb_razer_unit_count(void);
const char *neorgb_razer_unit_name(int unit);
/* index counts up from 0; returns 0 when the table has ended */
int neorgb_razer_unit_id(int unit, int index, uint16_t *vid, uint16_t *pid);

struct neorgb_bound;
/* What the kernel does when a USB interface with this protocol appears: the driver's match()
 * and probe().  NULL with *err set (negative errno) when the driver does not take it. */
struct neorgb_bound *neorgb_razer_bind(int unit, uint16_t vid, uint16_t pid, int ifnum,
                                       int protocol, int subclass, void *ctx, int *err);
/* remove(): the driver may still talk to the device here */
void neorgb_razer_unbind(struct neorgb_bound *b);

int neorgb_razer_attr_count(const struct neorgb_bound *b);
const char *neorgb_razer_attr_name(const struct neorgb_bound *b, int i);
int neorgb_razer_attr_readable(const struct neorgb_bound *b, int i);
int neorgb_razer_attr_writable(const struct neorgb_bound *b, int i);
unsigned int neorgb_razer_attr_mode(const struct neorgb_bound *b, int i);
/* An input report arrived from the device (the Kraken headsets answer output reports with one). */
void neorgb_razer_raw_event(struct neorgb_bound *b, const uint8_t *data, size_t size);
/* show(): copies at most cap bytes of the text; returns its real length or a negative errno */
ssize_t neorgb_razer_show(struct neorgb_bound *b, int i, uint8_t *out, size_t cap);
/* store(): the bytes are followed by a NUL, as in sysfs; returns bytes used or a negative errno */
ssize_t neorgb_razer_store(struct neorgb_bound *b, int i, const uint8_t *data, size_t len);

#endif
