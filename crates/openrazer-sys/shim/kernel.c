// SPDX-License-Identifier: GPL-3.0-or-later
// The kernel functions behind neorgb_kernel.h, and the entry points of neorgb_razer.h.
#define _GNU_SOURCE
#include <ctype.h>
#include <stdatomic.h>
#include <sys/random.h>
#include <time.h>

#include "neorgb_kernel.h"
#include "neorgb_razer.h"

/* ---- logging --------------------------------------------------------------------------- */

static int log_enabled(void)
{
    static atomic_int state; /* 0 unknown, 1 off, 2 on */
    int s = atomic_load(&state);
    if (!s) {
        s = getenv("NEORGB_RAZER_LOG") ? 2 : 1;
        atomic_store(&state, s);
    }
    return s == 2;
}

int printk(const char *fmt, ...)
{
    va_list ap;
    int n = 0;
    if (!log_enabled())
        return 0;
    va_start(ap, fmt);
    n = vfprintf(stderr, fmt, ap);
    va_end(ap);
    return n;
}

void neorgb_warn_once(bool *done, const char *file, int line, const char *fmt, ...)
{
    va_list ap;
    if (*done)
        return;
    *done = true;
    if (!log_enabled())
        return;
    fprintf(stderr, "openrazer: warning at %s:%d: ", file, line);
    va_start(ap, fmt);
    vfprintf(stderr, fmt, ap);
    va_end(ap);
    fputc('\n', stderr);
}

/* ---- time ------------------------------------------------------------------------------ */

static atomic_uint delay_percent = 100;

void neorgb_razer_set_delay_percent(unsigned int percent)
{
    atomic_store(&delay_percent, percent);
}

void neorgb_usleep(unsigned long us)
{
    struct timespec ts;
    us = us * atomic_load(&delay_percent) / 100;
    ts.tv_sec = us / 1000000;
    ts.tv_nsec = (long)(us % 1000000) * 1000;
    while (nanosleep(&ts, &ts) == -1 && errno == EINTR)
        ;
}

/* ---- mutex ----------------------------------------------------------------------------- */

void mutex_init(struct mutex *mu)
{
    pthread_mutex_init(&mu->m, NULL);
    mu->locked = 0;
}

void mutex_lock(struct mutex *mu)
{
    pthread_mutex_lock(&mu->m);
    mu->locked = 1;
}

void mutex_unlock(struct mutex *mu)
{
    mu->locked = 0;
    pthread_mutex_unlock(&mu->m);
}

int mutex_is_locked(struct mutex *mu)
{
    return mu->locked;
}

/* ---- strings and numbers --------------------------------------------------------------- */

/* The kernel's rules: one trailing newline is fine, anything else after the number is not. */
static int parse_unsigned(const char *s, unsigned int base, unsigned long long *res, unsigned long long max)
{
    char *end;
    unsigned long long v;
    if (!s || !*s)
        return -EINVAL;
    if (*s == '-' || isspace((unsigned char)*s) || *s == '+')
        return -EINVAL;
    if (base == 0 && s[0] == '0' && (s[1] == 'x' || s[1] == 'X'))
        base = 16;
    else if (base == 16 && s[0] == '0' && (s[1] == 'x' || s[1] == 'X'))
        s += 2;
    if (!*s)
        return -EINVAL;
    errno = 0;
    v = strtoull(s, &end, base);
    if (end == s)
        return -EINVAL;
    if (errno == ERANGE || v > max)
        return -ERANGE;
    if (*end == '\n')
        end++;
    if (*end)
        return -EINVAL;
    *res = v;
    return 0;
}

int kstrtoul(const char *s, unsigned int base, unsigned long *res)
{
    unsigned long long v;
    int r = parse_unsigned(s, base, &v, ~0UL);
    if (!r)
        *res = (unsigned long)v;
    return r;
}

int kstrtouint(const char *s, unsigned int base, unsigned int *res)
{
    unsigned long long v;
    int r = parse_unsigned(s, base, &v, 0xffffffffULL);
    if (!r)
        *res = (unsigned int)v;
    return r;
}

int kstrtou8(const char *s, unsigned int base, u8 *res)
{
    unsigned long long v;
    int r = parse_unsigned(s, base, &v, 0xff);
    if (!r)
        *res = (u8)v;
    return r;
}

int kstrtou16(const char *s, unsigned int base, u16 *res)
{
    unsigned long long v;
    int r = parse_unsigned(s, base, &v, 0xffff);
    if (!r)
        *res = (u16)v;
    return r;
}

struct devres_node {
    struct devres_node *next;
    max_align_t data[];
};

void *devm_kzalloc(struct device *dev, size_t size, int gfp)
{
    struct devres_node *n = calloc(1, sizeof(*n) + size);
    (void)gfp;
    if (!n)
        return NULL;
    n->next = dev->devres;
    dev->devres = n;
    return n->data;
}

void neorgb_devres_free(struct device *dev)
{
    struct devres_node *n = dev->devres;
    while (n) {
        struct devres_node *next = n->next;
        free(n);
        n = next;
    }
    dev->devres = NULL;
}

int kstrtoint(const char *s, unsigned int base, int *res)
{
    char *end;
    long long v;
    if (!s || !*s || isspace((unsigned char)*s))
        return -EINVAL;
    errno = 0;
    v = strtoll(s, &end, base);
    if (end == s)
        return -EINVAL;
    if (errno == ERANGE || v > INT32_MAX || v < INT32_MIN)
        return -ERANGE;
    if (*end == '\n')
        end++;
    if (*end)
        return -EINVAL;
    *res = (int)v;
    return 0;
}

int kstrtobool(const char *s, bool *res)
{
    if (!s)
        return -EINVAL;
    switch (s[0]) {
    case 'y': case 'Y': case '1':
        *res = true;
        return 0;
    case 'n': case 'N': case '0':
        *res = false;
        return 0;
    case 'o': case 'O':
        switch (s[1]) {
        case 'n': case 'N':
            *res = true;
            return 0;
        case 'f': case 'F':
            *res = false;
            return 0;
        }
    }
    return -EINVAL;
}

ssize_t strscpy(char *dst, const char *src, size_t size)
{
    size_t n;
    if (!size)
        return -E2BIG;
    if (!src)
        src = "";
    n = strnlen(src, size);
    if (n == size) {
        memcpy(dst, src, size - 1);
        dst[size - 1] = '\0';
        return -E2BIG;
    }
    memcpy(dst, src, n + 1);
    return (ssize_t)n;
}

void get_random_bytes(void *buf, int len)
{
    unsigned char *p = buf;
    while (len > 0) {
        ssize_t n = getrandom(p, (size_t)len, 0);
        if (n < 0 && errno == EINTR)
            continue;
        if (n <= 0)
            break;
        p += n;
        len -= (int)n;
    }
}

const char *dmi_get_system_info(int field)
{
    static const char *const names[] = {
        [DMI_BIOS_VENDOR] = "bios_vendor", [DMI_BIOS_VERSION] = "bios_version",
        [DMI_BIOS_DATE] = "bios_date", [DMI_SYS_VENDOR] = "sys_vendor",
        [DMI_PRODUCT_NAME] = "product_name", [DMI_PRODUCT_VERSION] = "product_version",
        [DMI_PRODUCT_SERIAL] = "product_serial", [DMI_PRODUCT_UUID] = "product_uuid",
        [DMI_PRODUCT_SKU] = "product_sku", [DMI_PRODUCT_FAMILY] = "product_family",
        [DMI_BOARD_VENDOR] = "board_vendor", [DMI_BOARD_NAME] = "board_name",
        [DMI_BOARD_VERSION] = "board_version", [DMI_BOARD_SERIAL] = "board_serial",
        [DMI_BOARD_ASSET_TAG] = "board_asset_tag", [DMI_CHASSIS_VENDOR] = "chassis_vendor",
        [DMI_CHASSIS_TYPE] = "chassis_type", [DMI_CHASSIS_VERSION] = "chassis_version",
        [DMI_CHASSIS_SERIAL] = "chassis_serial", [DMI_CHASSIS_ASSET_TAG] = "chassis_asset_tag",
    };
    static _Thread_local char value[128];
    char path[96];
    FILE *f;
    size_t n;

    value[0] = '\0';
    if (field <= 0 || (size_t)field >= ARRAY_SIZE(names) || !names[field])
        return value;
    snprintf(path, sizeof path, "/sys/class/dmi/id/%s", names[field]);
    f = fopen(path, "r"); /* unreadable without root for the serial: then it stays empty */
    if (!f)
        return value;
    n = fread(value, 1, sizeof value - 1, f);
    fclose(f);
    value[n] = '\0';
    value[strcspn(value, "\n")] = '\0';
    return value;
}

/* ---- driver model ---------------------------------------------------------------------- */

int device_create_file(struct device *dev, const struct device_attribute *attr)
{
    int i;
    for (i = 0; i < dev->nfiles; i++)
        if (dev->files[i] == attr)
            return -EEXIST; /* sysfs refuses a name twice, and so does the driver's goto exit_free */
    if (dev->nfiles == dev->capfiles) {
        int cap = dev->capfiles ? dev->capfiles * 2 : 32;
        const struct device_attribute **n = realloc(dev->files, (size_t)cap * sizeof *n);
        if (!n)
            return -ENOMEM;
        dev->files = n;
        dev->capfiles = cap;
    }
    dev->files[dev->nfiles++] = attr;
    return 0;
}

void device_remove_file(struct device *dev, const struct device_attribute *attr)
{
    int i;
    for (i = 0; i < dev->nfiles; i++) {
        if (dev->files[i] == attr) {
            memmove(&dev->files[i], &dev->files[i + 1], (size_t)(dev->nfiles - i - 1) * sizeof *dev->files);
            dev->nfiles--;
            return;
        }
    }
}

struct device *device_find_child(struct device *parent, void *data,
                                 int (*match)(struct device *dev, const void *data))
{
    (void)parent; (void)data; (void)match;
    return NULL; /* there are no sibling interfaces in here */
}

/* ---- USB ------------------------------------------------------------------------------- */

static neorgb_xfer_fn xfer_fn;

void neorgb_razer_set_xfer(neorgb_xfer_fn fn)
{
    xfer_fn = fn;
}

int usb_control_msg(struct usb_device *dev, unsigned int pipe, __u8 request, __u8 requesttype,
                    __u16 value, __u16 index, void *data, __u16 size, int timeout)
{
    (void)pipe; (void)timeout;
    if (!dev->neorgb_ctx || !xfer_fn)
        return -ENODEV;
    return xfer_fn(dev->neorgb_ctx, requesttype, request, value, index, data, size);
}

struct neorgb_bound {
    const struct hid_driver *driver;
    struct usb_device usb;
    struct usb_host_config config;
    struct usb_interface intf;
    struct usb_host_interface alt;
    struct hid_device hid;
};

/* The binding whose attribute this thread is reading or writing: what the waiting for an answer
 * reads goes to its driver. */
static __thread struct neorgb_bound *cur_bound;
/* the last question a driver waited for got no answer */
static __thread int no_answer;

static struct usb_interface *hid_intf(struct hid_device *hdev)
{
    return to_usb_interface(hdev->dev.parent);
}

/* The drivers are bound as interface 0 (one of them checks the number); the interrupt endpoints
 * are found by what the interface is instead: protocol, and subclass in the high byte. */
static __u16 neorgb_kind(struct usb_interface *intf)
{
    return (__u16)(intf->cur_altsetting->desc.bInterfaceProtocol |
                   intf->cur_altsetting->desc.bInterfaceSubClass << 8);
}

int hid_hw_output_report(struct hid_device *hdev, __u8 *buf, size_t len)
{
    struct usb_interface *intf = hid_intf(hdev);
    struct usb_device *usb = interface_to_usbdev(intf);
    if (!usb->neorgb_ctx || !xfer_fn || len == 0 || len > 0xffff)
        return -ENODEV;
    return xfer_fn(usb->neorgb_ctx, NEORGB_XFER_OUTPUT, 0, buf[0], neorgb_kind(intf), buf, (__u16)len);
}

static long now_ms(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (long)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

unsigned long wait_for_completion_timeout(struct completion *c, unsigned long timeout)
{
    long end = now_ms() + (long)timeout;
    while (!c->done) {
        struct neorgb_bound *b = cur_bound;
        struct usb_interface *intf;
        struct usb_device *usb;
        uint8_t buf[64];
        long left = end - now_ms();
        int n;
        if (left <= 0 || !b || !b->driver->raw_event || !xfer_fn)
            break;
        intf = hid_intf(&b->hid);
        usb = interface_to_usbdev(intf);
        if (!usb->neorgb_ctx)
            break;
        n = xfer_fn(usb->neorgb_ctx, NEORGB_XFER_INPUT, 0, (__u16)(left > 0xffff ? 0xffff : left),
                    neorgb_kind(intf), buf, sizeof buf);
        if (n < 0)
            break;
        if (n > 0)
            b->driver->raw_event(&b->hid, NULL, buf, n);
    }
    no_answer = !c->done;
    if (!c->done)
        return 0;
    {
        long left = end - now_ms();
        return left > 0 ? (unsigned long)left : 1;
    }
}

/* ---- the entry points for Rust ---------------------------------------------------------- */

/* Written by build.rs: one getter per driver file. */
struct neorgb_unit {
    const char *name;
    const struct hid_driver *(*driver)(void);
};
extern const struct neorgb_unit neorgb_units[];
extern const int neorgb_unit_total;

int neorgb_razer_unit_count(void)
{
    return neorgb_unit_total;
}

const char *neorgb_razer_unit_name(int unit)
{
    return unit >= 0 && unit < neorgb_unit_total ? neorgb_units[unit].name : NULL;
}

int neorgb_razer_unit_id(int unit, int index, uint16_t *vid, uint16_t *pid)
{
    const struct hid_device_id *id;
    int i;
    if (unit < 0 || unit >= neorgb_unit_total || index < 0)
        return 0;
    id = neorgb_units[unit].driver()->id_table;
    for (i = 0; id[i].vendor || id[i].product; i++) {
        if (i == index) {
            *vid = (uint16_t)id[i].vendor;
            *pid = (uint16_t)id[i].product;
            return 1;
        }
    }
    return 0;
}

/* What the kernel has for one bound interface; the usb_device is ours alone. */
struct neorgb_bound *neorgb_razer_bind(int unit, uint16_t vid, uint16_t pid, int ifnum,
                                       int protocol, int subclass, void *ctx, int *err)
{
    const struct hid_driver *drv;
    const struct hid_device_id *id;
    struct neorgb_bound *b;
    int ret;

    *err = -ENODEV;
    if (unit < 0 || unit >= neorgb_unit_total)
        return NULL;
    drv = neorgb_units[unit].driver();
    for (id = drv->id_table; id->vendor || id->product; id++)
        if (id->vendor == vid && id->product == pid)
            break;
    if (!id->vendor && !id->product)
        return NULL;

    b = calloc(1, sizeof *b);
    if (!b) {
        *err = -ENOMEM;
        return NULL;
    }
    b->driver = drv;
    b->usb.descriptor.idVendor = vid;
    b->usb.descriptor.idProduct = pid;
    b->usb.neorgb_ctx = ctx;
    b->usb.actconfig = &b->config;
    b->config.desc.bNumInterfaces = 1;
    b->config.interface[0] = &b->intf;
    b->alt.desc.bInterfaceNumber = (__u8)ifnum;
    b->alt.desc.bInterfaceSubClass = (__u8)subclass;
    b->alt.desc.bInterfaceProtocol = (__u8)protocol;
    b->intf.cur_altsetting = &b->alt;
    b->intf.dev.parent = &b->usb.dev;
    b->hid.dev.parent = &b->intf.dev;
    b->hid.vendor = vid;
    b->hid.product = pid;

    if (drv->match && !drv->match(&b->hid, false)) {
        free(b);
        return NULL;
    }
    ret = drv->probe ? drv->probe(&b->hid, id) : 0;
    if (ret) {
        free(b->hid.dev.files);
        free(b);
        *err = ret < 0 ? ret : -EIO;
        return NULL;
    }
    *err = 0;
    return b;
}

void neorgb_razer_unbind(struct neorgb_bound *b)
{
    if (!b)
        return;
    if (b->driver->remove)
        b->driver->remove(&b->hid);
    neorgb_devres_free(&b->usb.dev);
    neorgb_devres_free(&b->hid.dev);
    free(b->hid.dev.files);
    free(b);
}

int neorgb_razer_attr_count(const struct neorgb_bound *b)
{
    return b->hid.dev.nfiles;
}

static const struct device_attribute *attr_at(const struct neorgb_bound *b, int i)
{
    return i >= 0 && i < b->hid.dev.nfiles ? b->hid.dev.files[i] : NULL;
}

const char *neorgb_razer_attr_name(const struct neorgb_bound *b, int i)
{
    const struct device_attribute *a = attr_at(b, i);
    return a ? a->attr.name : NULL;
}

int neorgb_razer_attr_readable(const struct neorgb_bound *b, int i)
{
    const struct device_attribute *a = attr_at(b, i);
    return a && a->show;
}

int neorgb_razer_attr_writable(const struct neorgb_bound *b, int i)
{
    const struct device_attribute *a = attr_at(b, i);
    return a && a->store;
}

unsigned int neorgb_razer_attr_mode(const struct neorgb_bound *b, int i)
{
    const struct device_attribute *a = attr_at(b, i);
    return a ? a->attr.mode : 0;
}

void neorgb_razer_raw_event(struct neorgb_bound *b, const uint8_t *data, size_t size)
{
    uint8_t *copy;
    if (!b || !b->driver->raw_event)
        return;
    copy = malloc(size ? size : 1); /* the driver may write into it */
    if (!copy)
        return;
    memcpy(copy, data, size);
    b->driver->raw_event(&b->hid, NULL, copy, (int)size);
    free(copy);
}

ssize_t neorgb_razer_show(struct neorgb_bound *b, int i, uint8_t *out, size_t cap)
{
    const struct device_attribute *a = attr_at(b, i);
    char *page;
    ssize_t n;

    if (!a || !a->show)
        return -EIO;
    /* exactly one page, as sysfs gives it: a driver that writes past it is caught by ASan */
    page = calloc(1, PAGE_SIZE);
    if (!page)
        return -ENOMEM;
    {
        struct neorgb_bound *was = cur_bound;
        cur_bound = b;
        no_answer = 0;
        n = a->show(&b->hid.dev, (struct device_attribute *)a, page);
        cur_bound = was;
    }
    if (n >= 0 && no_answer)
        n = -ETIMEDOUT; /* what the driver gives instead is its default, not the device's value */
    if (n > PAGE_SIZE)
        n = -EIO; /* it overran the page: the kernel would have corrupted memory */
    if (n > 0)
        memcpy(out, page, (size_t)n < cap ? (size_t)n : cap);
    free(page);
    return n;
}

ssize_t neorgb_razer_store(struct neorgb_bound *b, int i, const uint8_t *data, size_t len)
{
    const struct device_attribute *a = attr_at(b, i);
    char *buf;
    ssize_t n;

    if (!a || !a->store)
        return -EIO;
    /* Exactly len + 1 bytes under the sanitizers, so that a driver reading past the end is caught.
     * Otherwise a zeroed page: such a read (razer_attr_write_dpi_stages does it by a few bytes
     * for a malformed write) then sees zeros instead of whatever the heap holds. */
#if defined(__SANITIZE_ADDRESS__) || (defined(__has_feature) && __has_feature(address_sanitizer))
    buf = calloc(1, len + 1);
#else
    buf = calloc(1, len + 1 > PAGE_SIZE ? len + 1 : PAGE_SIZE);
#endif
    if (!buf)
        return -ENOMEM;
    memcpy(buf, data, len);
    {
        struct neorgb_bound *was = cur_bound;
        cur_bound = b;
        n = a->store(&b->hid.dev, (struct device_attribute *)a, buf, len);
        cur_bound = was;
    }
    free(buf);
    return n;
}
