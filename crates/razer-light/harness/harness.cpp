// SPDX-License-Identifier: GPL-2.0-or-later
//
// Runs OpenRGB's Razer controller (the real RazerController, RazerDevices, the guard and the
// merged device list) against a fake hidapi that records what it is sent.  No hardware.

#include <atomic>
#include <chrono>
#include <cstdint>
#include <cstring>
#include <functional>
#include <map>
#include <mutex>
#include <string>
#include <thread>
#include <vector>
#include <hidapi.h>
#include "DeviceLockHooks.h"
#include "RazerController.h"
#include "RazerControlReport.h"
#include "RazerDevicesExtra.h"

// ---- the fake hidapi ----------------------------------------------------------------------

enum { EV_SET = 0, EV_GET = 1, EV_ACQUIRE = 2, EV_RELEASE = 3, EV_TIMEOUT = 9 };

struct hid_device_
{
    std::vector<unsigned char> last;
};

static std::mutex                           log_mutex;
static std::vector<unsigned char>           event_log;      // kind u8, thread u64, len u16, bytes

static uint64_t ThreadId()
{
    return (uint64_t)std::hash<std::thread::id>()(std::this_thread::get_id());
}

static void Log(unsigned char kind, const unsigned char* data, size_t len)
{
    std::lock_guard<std::mutex> l(log_mutex);
    uint64_t t = ThreadId();
    event_log.push_back(kind);
    event_log.insert(event_log.end(), (unsigned char*)&t, (unsigned char*)&t + 8);
    uint16_t n = (uint16_t)len;
    event_log.insert(event_log.end(), (unsigned char*)&n, (unsigned char*)&n + 2);
    event_log.insert(event_log.end(), data, data + len);
}

extern "C"
{
int HID_API_EXPORT hid_send_feature_report(hid_device* d, const unsigned char* data, size_t len)
{
    Log(EV_SET, data, len);
    d->last.assign(data, data + len);
    return (int)len;
}

// razer_report: 0 report id, 1 status, 2 transaction id, 3-4 packets, 5 protocol, 6 size,
// 7 class, 8 id, 9.. arguments
int HID_API_EXPORT hid_get_feature_report(hid_device* d, unsigned char* out, size_t len)
{
    Log(EV_GET, NULL, 0);
    if(d->last.size() < 91)
    {
        return -1;
    }
    unsigned char r[91];
    memcpy(r, d->last.data(), 91);
    r[1] = 2;
    unsigned char cls = r[7], cmd = r[8];
    if(cmd & 0x80)
    {
        memset(&r[9], 0, 80);
        if(cls == 0x00 && cmd == 0x81)      { r[9] = 1; r[10] = 7; }
        else if(cls == 0x00 && cmd == 0x82) { memcpy(&r[9], "XX0000000001\0", 13); }
        else if(cls == 0x00 && cmd == 0x86) { r[9] = 1; r[10] = 0; }
        else if(cls == 0x0F && cmd == 0x80) { r[9] = 0x05; r[12] = 1; r[13] = 1; r[6] = 10; }
        else if(cls == 0x0F && cmd == 0x81) { r[6] = 10; for(int i = 0; i < 9; i++) r[10 + i] = i + 1; }
    }
    size_t n = len < 91 ? len : 91;
    memcpy(out, r, n);
    return (int)n;
}

void HID_API_EXPORT hid_close(hid_device*) {}
}

// ---- the lock hooks -------------------------------------------------------------------------

static std::timed_mutex device_lock;

static void HookAcquire(const char*)
{
    if(!device_lock.try_lock_for(std::chrono::seconds(5)))
    {
        Log(EV_TIMEOUT, NULL, 0);
        return;
    }
    Log(EV_ACQUIRE, NULL, 0);
}

static void HookRelease(const char*)
{
    Log(EV_RELEASE, NULL, 0);
    device_lock.unlock();
}

// ---- what the test calls --------------------------------------------------------------------

extern "C"
{
struct RlDevice
{
    uint16_t    pid;
    uint8_t     type;
    uint8_t     matrix_type;
    uint8_t     tid;
    uint8_t     led;
    uint8_t     rows;
    uint8_t     cols;
    uint8_t     no_brightness;
    uint32_t    zone_leds;
    char        name[96];
};

void rl_merge() { razer_devices_merge(); }

unsigned int rl_device_count() { return RAZER_NUM_DEVICES; }

int rl_device(unsigned int i, RlDevice* out)
{
    if(i >= RAZER_NUM_DEVICES)
    {
        return 0;
    }
    const razer_device* d = device_list[i];
    memset(out, 0, sizeof(*out));
    out->pid = d->pid; out->type = d->type; out->matrix_type = d->matrix_type; out->tid = d->transaction_id;
    out->led = d->led_id; out->rows = d->rows; out->cols = d->cols; out->no_brightness = d->no_brightness;
    for(int z = 0; z < RAZER_MAX_ZONES; z++)
    {
        if(d->zones[z])
        {
            out->zone_leds += d->zones[z]->rows * d->zones[z]->cols;
        }
    }
    strncpy(out->name, d->name.c_str(), sizeof(out->name) - 1);
    return 1;
}

int rl_own_has_pid(uint16_t pid) { return razer_own_has_pid(pid); }

// Replaces the entry of pid by a copy with other values, as a wrong generator would write it.
int rl_mutate(uint16_t pid, int rows, int cols, int tid, int no_brightness)
{
    for(unsigned int i = 0; i < RAZER_NUM_DEVICES; i++)
    {
        if(device_list[i]->pid == pid)
        {
            razer_device* copy = new razer_device(*device_list[i]);
            if(rows >= 0) copy->rows = rows;
            if(cols >= 0) copy->cols = cols;
            if(tid >= 0)  copy->transaction_id = tid;
            if(no_brightness >= 0) copy->no_brightness = no_brightness;
            device_list[i] = copy;
            return 1;
        }
    }
    return 0;
}

void rl_hooks(int on)
{
    if(on) SetDeviceLockHooks(HookAcquire, HookRelease);
    else   SetDeviceLockHooks(NULL, NULL);
}

// Opens the device and shows the picture, one thread.  rgb is rows*cols colours as 0x00BBGGRR.
void rl_picture(uint16_t pid, const uint32_t* rgb, size_t n, int brightness, int with_open)
{
    const razer_device* d = NULL;
    for(unsigned int i = 0; i < RAZER_NUM_DEVICES; i++)
    {
        if(device_list[i]->pid == pid) d = device_list[i];
    }
    if(d == NULL) return;
    hid_device_ dev;
    { std::lock_guard<std::mutex> l(log_mutex); event_log.clear(); }
    RazerController* c = new RazerController(&dev, &dev, "/dev/rl-fake", pid, d->name);
    if(with_open)
    {
        // what the constructor of RGBController_Razer asks next
        c->GetFirmwareString();
        c->GetSerialString();
        if(d->type == DEVICE_TYPE_KEYBOARD)
        {
            c->GetKeyboardLayoutString();
            c->GetVariantName();
        }
        c->GetKeyboardLayoutType();
    }
    else
    {
        std::lock_guard<std::mutex> l(log_mutex);
        event_log.clear();
    }
    std::vector<RGBColor> colors(rgb, rgb + n);
    c->SetLEDs(colors.data(), colors.size());
    c->SetBrightness((unsigned char)brightness);
    delete c;
}

// Two threads on one device: the picture, and the queries a settings program makes.
void rl_contention(uint16_t pid, const uint32_t* rgb, size_t n)
{
    const razer_device* d = NULL;
    for(unsigned int i = 0; i < RAZER_NUM_DEVICES; i++)
    {
        if(device_list[i]->pid == pid) d = device_list[i];
    }
    if(d == NULL) return;
    hid_device_ dev;
    RazerController* c = new RazerController(&dev, &dev, "/dev/rl-fake", pid, d->name);
    { std::lock_guard<std::mutex> l(log_mutex); event_log.clear(); }
    std::vector<RGBColor> colors(rgb, rgb + n);
    std::thread a([&]() { for(int i = 0; i < 3; i++) c->SetLEDs(colors.data(), colors.size()); });
    std::thread b([&]() { for(int i = 0; i < 3; i++) { c->GetFirmwareString(); c->GetSerialString(); } });
    a.join();
    b.join();
    delete c;
}

size_t rl_log_size() { std::lock_guard<std::mutex> l(log_mutex); return event_log.size(); }

size_t rl_log_read(unsigned char* out, size_t cap)
{
    std::lock_guard<std::mutex> l(log_mutex);
    size_t n = event_log.size() < cap ? event_log.size() : cap;
    memcpy(out, event_log.data(), n);
    return n;
}

void rl_log_clear() { std::lock_guard<std::mutex> l(log_mutex); event_log.clear(); }

int rl_has_control_report(const unsigned char* d, size_t n) { return RazerHasControlReport(d, n); }
}
