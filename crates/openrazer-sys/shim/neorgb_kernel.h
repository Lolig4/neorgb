/* SPDX-License-Identifier: GPL-3.0-or-later */
/*
 * Stand-ins for the parts of the Linux kernel that OpenRazer's drivers use, so their
 * unchanged sources run in user space.  Every <linux/...> header of this directory just
 * includes this file: the drivers only need about fifty kernel functions in all.
 *
 * Nothing here talks to a device.  The one door to hardware is usb_control_msg(), which
 * ends in neorgb_razer_xfer() (implemented by the Rust crate, see src/lib.rs).
 */
#ifndef NEORGB_KERNEL_H
#define NEORGB_KERNEL_H

#include <errno.h>
#include <pthread.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/types.h>
#include <linux/types.h>

typedef __u8 u8;
typedef __u16 u16;
typedef __u32 u32;
typedef __u64 u64;
typedef __s8 s8;
typedef __s16 s16;
typedef __s32 s32;
typedef __s64 s64;

/* the drivers are written for this kernel; it picks the newer branch of their #if blocks */
#define LINUX_VERSION_CODE ((6 << 16) | (14 << 8))
#define KERNEL_VERSION(a, b, c) (((a) << 16) + ((b) << 8) + (c))
#define LINUX_HID_REPORT_RAW_EVENT_WITH_BUFFER_SIZE 1

#define PAGE_SIZE 4096
#define ARRAY_SIZE(a) (sizeof(a) / sizeof((a)[0]))
#define container_of(ptr, type, member) ((type *)((char *)(ptr) - offsetof(type, member)))
#define BITS_PER_BYTE 8
#define BITS_PER_LONG (sizeof(unsigned long) * 8)
#define BITS_TO_LONGS(n) (((n) + BITS_PER_LONG - 1) / BITS_PER_LONG)
#define DECLARE_BITMAP(name, bits) unsigned long name[BITS_TO_LONGS(bits)]
#define likely(x) __builtin_expect(!!(x), 1)
#define unlikely(x) __builtin_expect(!!(x), 0)
#define __user
#define __init
#define __exit

#ifndef __has_attribute
#define __has_attribute(x) 0
#endif

/* ---- logging -------------------------------------------------------------------------
 * Kernel messages are dropped unless NEORGB_RAZER_LOG is set in the environment. */
#define KERN_EMERG ""
#define KERN_ALERT ""
#define KERN_CRIT ""
#define KERN_ERR ""
#define KERN_WARNING ""
#define KERN_NOTICE ""
#define KERN_INFO ""
#define KERN_DEBUG ""
int printk(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
void neorgb_warn_once(bool *done, const char *file, int line, const char *fmt, ...)
    __attribute__((format(printf, 4, 5)));

#define dev_err(dev, ...) printk(__VA_ARGS__)
#define dev_warn(dev, ...) printk(__VA_ARGS__)
#define dev_info(dev, ...) printk(__VA_ARGS__)
#define dev_dbg(dev, ...) ((void)0)
#define hid_err(hdev, ...) printk(__VA_ARGS__)
#define hid_warn(hdev, ...) printk(__VA_ARGS__)
#define hid_info(hdev, ...) printk(__VA_ARGS__)
#define hid_dbg(hdev, ...) ((void)0)
#define pr_err(...) printk(__VA_ARGS__)
#define pr_warn(...) printk(__VA_ARGS__)
#define pr_info(...) printk(__VA_ARGS__)

/* Logged once per place, and the condition is returned. */
#define WARN_ON(cond) \
    ({ static bool neorgb_once_; int neorgb_c_ = !!(cond); \
       if (neorgb_c_) neorgb_warn_once(&neorgb_once_, __FILE__, __LINE__, "WARN_ON(%s)", #cond); \
       neorgb_c_; })
#define WARN_ONCE(cond, ...) \
    ({ static bool neorgb_once_; int neorgb_c_ = !!(cond); \
       if (neorgb_c_) neorgb_warn_once(&neorgb_once_, __FILE__, __LINE__, __VA_ARGS__); \
       neorgb_c_; })
#define BUG_ON(cond) ((void)WARN_ON(cond))

/* ---- memory: plain libc ---------------------------------------------------------------- */
typedef unsigned int gfp_t;
#define GFP_KERNEL 0
#define kzalloc(size, gfp) calloc(1, (size))
#define kmalloc(size, gfp) malloc(size)
#define kfree(p) free(p)
static inline void *kmemdup(const void *src, size_t len, gfp_t gfp)
{
    void *p = malloc(len ? len : 1);
    if (p)
        memcpy(p, src, len);
    return p;
}

/* ---- module glue: every driver file is its own unit, selected with -DNEORGB_UNIT=name --- */
#define MODULE_AUTHOR(x)
#define MODULE_DESCRIPTION(x)
#define MODULE_VERSION(x)
#define MODULE_LICENSE(x)
#define MODULE_DEVICE_TABLE(type, name)
#define module_init(x)
#define module_exit(x)

/* ---- time ------------------------------------------------------------------------------ */
void neorgb_usleep(unsigned long us);
#define usleep_range(min, max) neorgb_usleep(min)
#define fsleep(us) neorgb_usleep(us)
#ifndef ENOTSUPP
#define ENOTSUPP 524 /* kernel-internal */
#endif
#ifndef ERESTARTSYS
#define ERESTARTSYS 512
#endif
#define msleep(ms) neorgb_usleep((unsigned long)(ms) * 1000)
#define mdelay(ms) neorgb_usleep((unsigned long)(ms) * 1000)
typedef s64 ktime_t;
#define ms_to_ktime(ms) ((ktime_t)(ms) * 1000000)

/* ---- mutex: real, so locking mistakes of the driver show up ---------------------------- */
struct mutex {
    pthread_mutex_t m;
    volatile int locked;
};
void mutex_init(struct mutex *mu);
void mutex_lock(struct mutex *mu);
void mutex_unlock(struct mutex *mu);
int mutex_is_locked(struct mutex *mu);

/* ---- strings and numbers --------------------------------------------------------------- */
#define simple_strtoul(s, end, base) strtoul(s, end, base)
#define simple_strtol(s, end, base) strtol(s, end, base)
int kstrtouint(const char *s, unsigned int base, unsigned int *res);
int kstrtoint(const char *s, unsigned int base, int *res);
int kstrtoul(const char *s, unsigned int base, unsigned long *res);
int kstrtou8(const char *s, unsigned int base, u8 *res);
int kstrtou16(const char *s, unsigned int base, u16 *res);
int kstrtobool(const char *s, bool *res);
ssize_t strscpy(char *dst, const char *src, size_t size);
void get_random_bytes(void *buf, int len);

/* ---- bit operations -------------------------------------------------------------------- */
static inline void __set_bit(unsigned int nr, volatile unsigned long *addr)
{
    addr[nr / BITS_PER_LONG] |= 1UL << (nr % BITS_PER_LONG);
}
#define set_bit __set_bit
static inline void clear_bit(unsigned int nr, volatile unsigned long *addr)
{
    addr[nr / BITS_PER_LONG] &= ~(1UL << (nr % BITS_PER_LONG));
}
static inline int test_bit(unsigned int nr, const volatile unsigned long *addr)
{
    return (addr[nr / BITS_PER_LONG] >> (nr % BITS_PER_LONG)) & 1;
}
static inline void bitmap_set(unsigned long *map, unsigned int start, unsigned int nbits)
{
    while (nbits--)
        __set_bit(start++, map);
}

/* ---- DMI (blade laptops read their serial from here) ------------------------------------ */
enum dmi_field {
    DMI_NONE, DMI_BIOS_VENDOR, DMI_BIOS_VERSION, DMI_BIOS_DATE, DMI_SYS_VENDOR,
    DMI_PRODUCT_NAME, DMI_PRODUCT_VERSION, DMI_PRODUCT_SERIAL, DMI_PRODUCT_UUID,
    DMI_PRODUCT_SKU, DMI_PRODUCT_FAMILY, DMI_BOARD_VENDOR, DMI_BOARD_NAME,
    DMI_BOARD_VERSION, DMI_BOARD_SERIAL, DMI_BOARD_ASSET_TAG, DMI_CHASSIS_VENDOR,
    DMI_CHASSIS_TYPE, DMI_CHASSIS_VERSION, DMI_CHASSIS_SERIAL, DMI_CHASSIS_ASSET_TAG,
};
const char *dmi_get_system_info(int field);

/* ---- driver model: device, sysfs files -------------------------------------------------- */
struct bus_type {
    const char *name;
};
struct device;
struct attribute {
    const char *name;
    unsigned short mode;
};
struct device_attribute {
    struct attribute attr;
    ssize_t (*show)(struct device *dev, struct device_attribute *attr, char *buf);
    ssize_t (*store)(struct device *dev, struct device_attribute *attr, const char *buf, size_t count);
};
#define DEVICE_ATTR(_name, _mode, _show, _store) \
    struct device_attribute dev_attr_##_name = { \
        .attr = { .name = #_name, .mode = _mode }, .show = _show, .store = _store }

struct device {
    struct device *parent;
    const struct bus_type *bus;
    void *driver_data;
    /* the files the driver created: this is what a probe tells us about a device */
    const struct device_attribute **files;
    int nfiles;
    int capfiles;
    /* devm_ allocations, freed when the binding goes */
    void *devres;
};
static inline void *dev_get_drvdata(const struct device *dev) { return dev->driver_data; }
static inline void dev_set_drvdata(struct device *dev, void *data) { dev->driver_data = data; }
void *devm_kzalloc(struct device *dev, size_t size, int gfp);
void neorgb_devres_free(struct device *dev);
int device_create_file(struct device *dev, const struct device_attribute *attr);
void device_remove_file(struct device *dev, const struct device_attribute *attr);
struct device *device_find_child(struct device *parent, void *data,
                                 int (*match)(struct device *dev, const void *data));
static inline void put_device(struct device *dev) { (void)dev; }

/* ---- USB: just what the drivers read, plus the one function that carries data ---------- */
#define USB_DIR_OUT 0x00
#define USB_DIR_IN 0x80
#define USB_TYPE_CLASS (0x01 << 5)
#define USB_RECIP_INTERFACE 0x01
#define USB_CTRL_SET_TIMEOUT 5000
#define USB_CTRL_GET_TIMEOUT 5000
#define USB_INTERFACE_PROTOCOL_NONE 0
#define USB_INTERFACE_PROTOCOL_KEYBOARD 1
#define USB_INTERFACE_PROTOCOL_MOUSE 2
#define HID_REQ_GET_REPORT 0x01
#define HID_REQ_SET_REPORT 0x09

struct usb_device_descriptor {
    __u16 idVendor;
    __u16 idProduct;
};
struct usb_interface_descriptor {
    __u8 bInterfaceNumber;
    __u8 bInterfaceClass;
    __u8 bInterfaceSubClass;
    __u8 bInterfaceProtocol;
};
struct usb_config_descriptor {
    __u8 bNumInterfaces;
};
struct usb_host_interface {
    struct usb_interface_descriptor desc;
};
struct usb_interface {
    struct device dev;
    struct usb_host_interface *cur_altsetting;
};
struct usb_host_config {
    struct usb_config_descriptor desc;
    struct usb_interface *interface[1];
};
struct usb_device {
    struct device dev;
    struct usb_device_descriptor descriptor;
    struct usb_host_config *actconfig;
    void *neorgb_ctx; /* handed back to neorgb_razer_xfer() */
};
#define to_usb_interface(d) container_of(d, struct usb_interface, dev)
#define to_usb_device(d) container_of(d, struct usb_device, dev)
#define interface_to_usbdev(intf) to_usb_device((intf)->dev.parent)
static inline struct usb_interface *usb_ifnum_to_if(const struct usb_device *dev, unsigned int ifnum)
{
    return ifnum < dev->actconfig->desc.bNumInterfaces ? dev->actconfig->interface[0] : NULL;
}
static inline void usb_disable_autosuspend(struct usb_device *dev) { (void)dev; }
#define usb_sndctrlpipe(dev, endpoint) (0)
#define usb_rcvctrlpipe(dev, endpoint) (1)
int usb_control_msg(struct usb_device *dev, unsigned int pipe, __u8 request, __u8 requesttype,
                    __u16 value, __u16 index, void *data, __u16 size, int timeout);
/* Newer drivers use the managed variants: 0 on success, a negative errno otherwise, and a short
 * answer is -EREMOTEIO.  The data pointer is only read (send) or written (recv). */
static inline int usb_control_msg_send(struct usb_device *dev, __u8 endpoint, __u8 request, __u8 requesttype,
                                       __u16 value, __u16 index, const void *data, __u16 size, int timeout, int gfp)
{
    int r = usb_control_msg(dev, 0, request, requesttype, value, index, (void *)data, size, timeout);
    (void)endpoint; (void)gfp;
    return r < 0 ? r : (r == size ? 0 : -EREMOTEIO);
}
static inline int usb_control_msg_recv(struct usb_device *dev, __u8 endpoint, __u8 request, __u8 requesttype,
                                       __u16 value, __u16 index, void *data, __u16 size, int timeout, int gfp)
{
    int r = usb_control_msg(dev, 0, request, requesttype, value, index, data, size, timeout);
    (void)endpoint; (void)gfp;
    return r < 0 ? r : (r == size ? 0 : -EREMOTEIO);
}

/* ---- HID --------------------------------------------------------------------------------- */
#define BUS_USB 0x03
#define HID_CONNECT_DEFAULT 0
#define HID_INPUT_REPORT 0
#define HID_UP_GENDESK 0x00010000
#define HID_UP_BUTTON 0x00090000
#define HID_GD_WHEEL 0x00010038
#define HID_TYPE_USBMOUSE 2
#define HID_USB_DEVICE(ven, prod) .bus = BUS_USB, .vendor = (ven), .product = (prod)

struct hid_device_id {
    __u16 bus;
    __u32 vendor;
    __u32 product;
};
struct hid_input;
struct hid_field;
struct hid_report;
struct hid_usage {
    __u32 hid;
    __u16 type;
    __u16 code;
};
struct hid_field {
    __u32 application;
    struct hid_input *hidinput;
};
struct input_dev {
    unsigned long evbit[BITS_TO_LONGS(0x20)];
    unsigned long keybit[BITS_TO_LONGS(0x300)];
};
struct hid_input {
    struct input_dev *input;
};
struct hid_device {
    struct device dev;
    __u32 vendor;
    __u32 product;
    __u32 type;
};
struct hid_driver {
    const char *name;
    const struct hid_device_id *id_table;
    bool (*match)(struct hid_device *hdev, bool ignore_special_driver);
    int (*probe)(struct hid_device *hdev, const struct hid_device_id *id);
    void (*remove)(struct hid_device *hdev);
    int (*raw_event)(struct hid_device *hdev, struct hid_report *report, u8 *data, int size);
    int (*event)(struct hid_device *hdev, struct hid_field *field, struct hid_usage *usage, __s32 value);
    int (*input_mapping)(struct hid_device *hdev, struct hid_input *hidinput, struct hid_field *field,
                         struct hid_usage *usage, unsigned long **bit, int *max);
    int (*input_configured)(struct hid_device *hdev, struct hid_input *hidinput);
};
static inline void *hid_get_drvdata(struct hid_device *hdev) { return dev_get_drvdata(&hdev->dev); }
static inline void hid_set_drvdata(struct hid_device *hdev, void *data) { dev_set_drvdata(&hdev->dev, data); }
/* no report descriptor to parse and no input device to create: the drivers' input side is unused */
static inline int hid_parse(struct hid_device *hdev) { (void)hdev; return 0; }
static inline int hid_hw_start(struct hid_device *hdev, unsigned int mask) { (void)hdev; (void)mask; return 0; }
static inline void hid_hw_stop(struct hid_device *hdev) { (void)hdev; }
static inline void hid_map_usage(struct hid_input *hi, struct hid_usage *usage, unsigned long **bit,
                                 int *max, __u8 type, unsigned int c)
{
    (void)hi; (void)usage; (void)bit; (void)max; (void)type; (void)c;
}
/* five arguments before kernel 6.17, six after: the driver chooses, nothing happens either way */
#define hid_report_raw_event(...) 0

/* Interrupt OUT: the BlackShark sends its commands this way and gets the answers in raw_event */
int hid_hw_output_report(struct hid_device *hdev, __u8 *buf, size_t len);
static inline int hid_hw_open(struct hid_device *hdev) { (void)hdev; return 0; }
static inline void hid_hw_close(struct hid_device *hdev) { (void)hdev; }

#ifndef min_t
#define min_t(type, x, y) ({ type _x = (x); type _y = (y); _x < _y ? _x : _y; })
#define max_t(type, x, y) ({ type _x = (x); type _y = (y); _x > _y ? _x : _y; })
#define min3(x, y, z) ({ __typeof__(x) _a = (x), _b = (y), _c = (z); \
                         _a < _b ? (_a < _c ? _a : _c) : (_b < _c ? _b : _c); })
#define DIV_ROUND_CLOSEST(x, d) ({ __typeof__(x) _x = (x); __typeof__(d) _d = (d); \
                                   ((_x) > 0) == ((_d) > 0) ? (_x + _d / 2) / _d : (_x - _d / 2) / _d; })
#endif

/* ---- completions: a driver waits for raw_event to answer.  Here the waiting reads the input
 * reports itself (there is no interrupt) and hands them to raw_event until it is done. ------ */
#define HZ 1000
#define msecs_to_jiffies(ms) ((unsigned long)(ms))
#ifndef READ_ONCE
#define READ_ONCE(x) (*(const volatile __typeof__(x) *)&(x))
#define WRITE_ONCE(x, v) (*(volatile __typeof__(x) *)&(x) = (v))
#endif
struct completion {
    volatile int done;
};
static inline void init_completion(struct completion *c) { c->done = 0; }
static inline void reinit_completion(struct completion *c) { c->done = 0; }
static inline void complete(struct completion *c) { c->done = 1; }
/* jiffies left (at least 1) when it completed, 0 on timeout */
unsigned long wait_for_completion_timeout(struct completion *c, unsigned long timeout);

/* ---- work: only the BlackShark uses it, to read the identity early; it reads it lazily too,
 * so the work never runs here (nothing may reach the device while probing anyway) ----------- */
struct work_struct {
    int unused;
};
struct delayed_work {
    struct work_struct work;
    void (*fn)(struct work_struct *);
};
#define INIT_DELAYED_WORK(w, f) ((w)->fn = (f))
#define to_delayed_work(w) container_of(w, struct delayed_work, work)
#define schedule_delayed_work(w, delay) ((void)(w), (void)(delay), true)
#define cancel_delayed_work_sync(w) ((void)(w), false)

/* The drivers' own checks of what kernel they run on: here every device is on USB. */
#define hid_is_usb(hdev) ((void)(hdev), 1)

/* ---- input: the drivers set capabilities and report events; there is no input device ----- */
#define input_set_capability(dev, type, code) ((void)0)
#define input_event(dev, type, code, value) ((void)0)
#define input_report_key(dev, code, value) ((void)0)
#define input_report_rel(dev, code, value) ((void)0)
#define input_sync(dev) ((void)0)

/* ---- hrtimer: only the wheel-tilt repeat uses it, and it needs input events --------------- */
enum hrtimer_restart { HRTIMER_NORESTART, HRTIMER_RESTART };
enum hrtimer_mode { HRTIMER_MODE_REL };
#define CLOCK_MONOTONIC_NEORGB 1
struct hrtimer {
    enum hrtimer_restart (*function)(struct hrtimer *);
};
#define hrtimer_setup(t, fn, clock, mode) ((t)->function = (fn))
#define hrtimer_init(t, clock, mode) ((void)0)
#define hrtimer_start_range_ns(t, tim, delta, mode) ((void)0)
#define hrtimer_forward_now(t, interval) ((void)0)
#define hrtimer_cancel(t) ((void)0)

/* ---- one driver file = one unit -------------------------------------------------------- */
#define NEORGB_PASTE2(a, b) a##b
#define NEORGB_PASTE(a, b) NEORGB_PASTE2(a, b)
/* module_hid_driver() registers a driver at load time; here it gives the unit a getter */
#define module_hid_driver(drv) \
    const struct hid_driver *NEORGB_PASTE(neorgb_unit_, NEORGB_UNIT)(void) { return &(drv); }

/* last, so that the guard above is already set when the shim's own copy comes back here */
#ifndef clamp
#define clamp(val, lo, hi) ({ __typeof__(val) _v = (val); __typeof__(val) _lo = (lo); __typeof__(val) _hi = (hi); \
                              _v < _lo ? _lo : (_v > _hi ? _hi : _v); })
#endif
/* ---- helpers newer drivers use ------------------------------------------------------------- */
#ifndef __must_check
#define __must_check
#endif
#ifndef __printf
#define __printf(a, b) __attribute__((format(printf, a, b)))
#endif
#ifndef static_assert
#define static_assert _Static_assert
#endif
static inline size_t size_mul(size_t a, size_t b) { return a * b; }
static inline int sysfs_emit(char *buf, const char *fmt, ...) __printf(2, 3);
static inline int sysfs_emit(char *buf, const char *fmt, ...)
{
    va_list ap;
    int n;
    va_start(ap, fmt);
    n = vsnprintf(buf, PAGE_SIZE, fmt, ap);
    va_end(ap);
    return n >= PAGE_SIZE ? PAGE_SIZE - 1 : n;
}

#include <linux/input-event-codes.h>

#endif
