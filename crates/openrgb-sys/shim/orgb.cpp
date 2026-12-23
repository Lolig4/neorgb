// SPDX-License-Identifier: GPL-2.0-or-later
//
// extern "C" shim over OpenRGB's ResourceManager / DetectionManager / RGBController.
// See orgb.h for the contract.

// Standard headers first, so that the `private` redefinition below only touches OpenRGB's own
// header. DetectionManager keeps its detector tables private and offers no way to list the
// compiled-in detectors; reading them is the only reason for the redefinition (layout is not
// affected; the same compiler builds both translation units).
#include <algorithm>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <functional>
#include <map>
#include <memory>
#include <mutex>
#include <set>
#include <shared_mutex>
#include <string>
#include <thread>
#include <unordered_map>
#include <vector>
#include <nlohmann/json.hpp>

#define private public
#include "RGBController_RoccatKoneXPAir.h"
#include "RGBController_ZotacV2GPU.h"
#include "DetectionManager.h"
#undef private

#include "DeviceLockHooks.h"

#include "LogManager.h"
#include "ResourceManager.h"
#include "RGBController.h"
#include "SettingsManager.h"

#include "orgb.h"

#include <stdlib.h>
#include <unistd.h>

namespace
{

/*-----------------------------------------------------------------------------*\
| Error plumbing                                                                |
\*-----------------------------------------------------------------------------*/
thread_local std::string g_last_error;

int fail(int code, const std::string& msg)
{
    g_last_error = msg;
    return code;
}

#define ORGB_GUARD_BEGIN try {
#define ORGB_GUARD_END                                                              \
    } catch(const std::exception& e) { return fail(ORGB_ERR_INTERNAL, std::string("exception: ") + e.what()); } \
      catch(...) { return fail(ORGB_ERR_INTERNAL, "unknown exception"); }

#define ORGB_GUARD_END_PTR                                                          \
    } catch(const std::exception& e) { g_last_error = std::string("exception: ") + e.what(); return nullptr; } \
      catch(...) { g_last_error = "unknown exception"; return nullptr; }

char* dup_string(const std::string& s)
{
    char* p = static_cast<char*>(malloc(s.size() + 1));
    if(p)
    {
        memcpy(p, s.c_str(), s.size() + 1);
    }
    return p;
}

std::string clean(std::string s)
{
    for(char& c : s)
    {
        if(c == '\t' || c == '\n' || c == '\r')
        {
            c = ' ';
        }
    }
    return s;
}

/*-----------------------------------------------------------------------------*\
| Process state                                                                 |
\*-----------------------------------------------------------------------------*/
enum class State { Fresh, Running, ShutDown };

std::mutex          g_state_mutex;
State               g_state = State::Fresh;

/* Bumped (from OpenRGB's detection thread) whenever controllers were removed. Handles from
 * before such a change get new serial numbers at the next call, i.e. become stale. */
std::atomic<uint64_t> g_removal_epoch{0};

struct Registry
{
    std::unordered_map<RGBController*, uint64_t> serial;
    uint64_t                                     next = 1;
    uint64_t                                     seen_epoch = 0;
};
Registry g_registry;

void detection_callback(void*, unsigned int reason)
{
    if(reason == DETECTIONMANAGER_UPDATE_REASON_RGBCONTROLLER_UNREGISTERED
    || reason == DETECTIONMANAGER_UPDATE_REASON_RGBCONTROLLER_LIST_CLEARED)
    {
        g_removal_epoch.fetch_add(1);
    }
}

/* Holds OpenRGB's device-list lock; every device access in this file goes through one. Because
 * the list lock is also taken by the code that removes controllers from the list before they
 * are deleted, a pointer obtained here stays valid until the guard is released. */
class ListGuard
{
public:
    ListGuard()
    {
        DetectionManager::get()->LockRGBControllers();
        std::vector<RGBController*>& list = DetectionManager::get()->GetRGBControllers();
        uint64_t epoch = g_removal_epoch.load();
        if(epoch != g_registry.seen_epoch)
        {
            g_registry.serial.clear();
            g_registry.seen_epoch = epoch;
        }
        for(RGBController* c : list)
        {
            if(g_registry.serial.find(c) == g_registry.serial.end())
            {
                g_registry.serial[c] = g_registry.next++;
            }
        }
    }
    ~ListGuard() { DetectionManager::get()->UnlockRGBControllers(); }
    ListGuard(const ListGuard&) = delete;
    ListGuard& operator=(const ListGuard&) = delete;

    std::vector<RGBController*>& list() { return DetectionManager::get()->GetRGBControllers(); }

    RGBController* find(orgb_dev d)
    {
        std::vector<RGBController*>& l = list();
        if(d.index >= l.size())
        {
            return nullptr;
        }
        RGBController* c = l[d.index];
        auto it = g_registry.serial.find(c);
        if(it == g_registry.serial.end() || it->second != d.serial)
        {
            return nullptr;
        }
        return c;
    }
};

bool running()
{
    std::lock_guard<std::mutex> l(g_state_mutex);
    return g_state == State::Running;
}

#define REQUIRE_RUNNING()                                                           \
    if(!running()) { return fail(ORGB_ERR_NOT_INIT, "openrgb is not initialised"); }

#define REQUIRE_RUNNING_PTR()                                                       \
    if(!running()) { g_last_error = "openrgb is not initialised"; return nullptr; }

#define WITH_DEVICE(d, ctl)                                                         \
    ListGuard guard__;                                                              \
    RGBController* ctl = guard__.find(d);                                           \
    if(!ctl) { return fail(ORGB_ERR_STALE, "device handle is stale"); }

/*-----------------------------------------------------------------------------*\
| Detectors                                                                     |
\*-----------------------------------------------------------------------------*/
struct DetectorEntry
{
    std::string kind;
    bool        default_enabled;
    std::string name;
};

std::vector<DetectorEntry> collect_detectors()
{
    DetectionManager*          dm = DetectionManager::get();
    std::vector<DetectorEntry> all;

    for(size_t i = 0; i < dm->i2c_device_detector_strings.size(); i++)
        all.push_back({"i2c", dm->i2c_device_detector_default_enabled[i], dm->i2c_device_detector_strings[i]});
    for(const auto& b : dm->i2c_dram_device_detectors)
        all.push_back({"i2c_dram", b.enabled_by_default, b.name});
    for(const auto& b : dm->i2c_pci_device_detectors)
        all.push_back({"i2c_pci", b.enabled_by_default, b.name});
    for(const auto& b : dm->hid_generic_detectors)
        all.push_back({"hid", b.enabled_by_default, b.name});
    for(const auto& b : dm->hid_specific_detectors)
        all.push_back({"hid", b.enabled_by_default, b.name});
    for(const auto& b : dm->hid_wrapped_generic_detectors)
        all.push_back({"hid_wrapped", b.enabled_by_default, b.name});
    for(const auto& b : dm->hid_wrapped_specific_detectors)
        all.push_back({"hid_wrapped", b.enabled_by_default, b.name});
    for(const auto& b : dm->usb_serial_detectors)
        all.push_back({"usb_serial", b.enabled_by_default, b.name});
    for(size_t i = 0; i < dm->device_detector_strings.size(); i++)
        all.push_back({"other", dm->device_detector_default_enabled[i], dm->device_detector_strings[i]});
    for(const auto& n : dm->dynamic_detector_strings)
        all.push_back({"dynamic", true, n});

    /* OpenRGB switches detectors by name, and many HID entries share one: list each name once. */
    std::set<std::string>      seen;
    std::vector<DetectorEntry> unique;
    for(auto& e : all)
    {
        if(seen.insert(e.name).second)
        {
            unique.push_back(e);
        }
    }
    std::sort(unique.begin(), unique.end(), [](const DetectorEntry& a, const DetectorEntry& b) { return a.name < b.name; });
    return unique;
}

nlohmann::json get_json_settings(const char* key)
{
    return ResourceManager::get()->GetSettingsManager()->GetSettings(key);
}

bool detector_enabled_now(const nlohmann::json& detectors_settings, const DetectorEntry& e)
{
    if(detectors_settings.contains("detectors") && detectors_settings["detectors"].contains(e.name))
    {
        const auto& v = detectors_settings["detectors"][e.name];
        if(v.is_boolean())
        {
            return v.get<bool>();
        }
    }
    return e.default_enabled;
}

/*-----------------------------------------------------------------------------*\
| Device description                                                            |
\*-----------------------------------------------------------------------------*/
/* The LED index of every matrix cell, row by row, "-" where no LED sits; empty without a map. */
static std::string matrix_cells(const matrix_map_type& m)
{
    std::string out;
    if(m.map.size() != (size_t)m.height * m.width)
    {
        return out;
    }
    for(size_t i = 0; i < m.map.size(); i++)
    {
        if(i)
        {
            out += ",";
        }
        out += m.map[i] == 0xFFFFFFFF ? std::string("-") : std::to_string(m.map[i]);
    }
    return out;
}

/* What follows the index and the name of a mode, see orgb_devices(). */
std::string mode_fields(std::initializer_list<unsigned> values, const std::vector<RGBColor>& colors)
{
    std::string out;
    for(unsigned v : values) out += "\t" + std::to_string(v);
    out += "\t";
    for(size_t i = 0; i < colors.size(); i++) out += (i ? "," : "") + std::to_string((unsigned)colors[i]);
    return out;
}

void describe(std::string& out, RGBController* c, uint32_t index, uint64_t serial)
{
    char buf[64];
    out += "device\t" + std::to_string(index) + "\t" + std::to_string(serial) + "\n";
    out += "name\t" + clean(c->GetName()) + "\n";
    out += "vendor\t" + clean(c->GetVendor()) + "\n";
    out += "description\t" + clean(c->GetDescription()) + "\n";
    out += "version\t" + clean(c->GetVersion()) + "\n";
    out += "serial\t" + clean(c->GetSerial()) + "\n";
    out += "location\t" + clean(c->GetLocation()) + "\n";
    out += "display_name\t" + clean(c->GetDisplayName()) + "\n";
    out += "type\t" + std::to_string((int)c->GetDeviceType()) + "\t" + clean(RGBController::DeviceTypeToString(c->GetDeviceType())) + "\n";
    out += "flags\t" + std::to_string((unsigned)c->GetFlags()) + "\n";
    out += "active_mode\t" + std::to_string(c->GetActiveMode()) + "\n";

    for(unsigned z = 0; z < c->GetZoneCount(); z++)
    {
        out += "zone\t" + std::to_string(z)
            + "\t" + clean(c->GetZoneName(z))
            + "\t" + std::to_string((int)c->GetZoneType(z))
            + "\t" + std::to_string(c->GetZoneLEDsCount(z))
            + "\t" + std::to_string(c->GetZoneLEDsMin(z))
            + "\t" + std::to_string(c->GetZoneLEDsMax(z))
            + "\t" + std::to_string(c->GetZoneStartIndex(z))
            + "\t" + std::to_string((unsigned)c->GetZoneFlags(z))
            + "\t" + std::to_string(c->GetZoneMatrixMapHeight(z))
            + "\t" + std::to_string(c->GetZoneMatrixMapWidth(z))
            + "\t" + matrix_cells(c->GetZoneMatrixMap(z)) + "\n";
    }
    for(unsigned l = 0; l < c->GetLEDCount(); l++)
    {
        snprintf(buf, sizeof(buf), "%u", (unsigned)c->GetColor(l));
        out += "led\t" + std::to_string(l) + "\t" + clean(c->GetLEDName(l)) + "\t" + buf + "\n";
    }
    for(unsigned m = 0; m < c->GetModeCount(); m++)
    {
        std::vector<RGBColor> colors;
        for(unsigned i = 0; i < c->GetModeColorsCount(m); i++) colors.push_back(c->GetModeColor(m, i));
        out += "mode\t" + std::to_string(m) + "\t" + clean(c->GetModeName(m))
            + mode_fields({ c->GetModeFlags(m), c->GetModeColorMode(m),
                            c->GetModeSpeedMin(m), c->GetModeSpeedMax(m), c->GetModeSpeed(m),
                            c->GetModeBrightnessMin(m), c->GetModeBrightnessMax(m), c->GetModeBrightness(m),
                            c->GetModeDirection(m), c->GetModeColorsMin(m), c->GetModeColorsMax(m) }, colors) + "\n";
    }
    for(unsigned z = 0; z < c->GetZoneCount(); z++)
    {
        for(unsigned m = 0; m < c->GetZoneModeCount(z); m++)
        {
            std::vector<RGBColor> colors;
            for(unsigned i = 0; i < c->GetZoneModeColorsCount(z, m); i++) colors.push_back(c->GetZoneModeColor(z, m, i));
            out += "zone_mode\t" + std::to_string(m) + "\t" + clean(c->GetZoneModeName(z, m))
                + mode_fields({ c->GetZoneModeFlags(z, m), c->GetZoneModeColorMode(z, m),
                                c->GetZoneModeSpeedMin(z, m), c->GetZoneModeSpeedMax(z, m), c->GetZoneModeSpeed(z, m),
                                c->GetZoneModeBrightnessMin(z, m), c->GetZoneModeBrightnessMax(z, m), c->GetZoneModeBrightness(z, m),
                                c->GetZoneModeDirection(z, m), c->GetZoneModeColorsMin(z, m), c->GetZoneModeColorsMax(z, m) }, colors)
                + "\t" + std::to_string(z) + "\n";
        }
    }
    out += "end\n";
}

} // namespace

/*=================================================================================*\
| Public API                                                                        |
\*=================================================================================*/
extern "C"
{

const char* orgb_last_error(void)
{
    return g_last_error.c_str();
}

void orgb_free(char* s)
{
    free(s);
}

int orgb_init(const char* config_dir, int log_level, int log_to_console)
{
    ORGB_GUARD_BEGIN
    if(!config_dir || !*config_dir)
    {
        return fail(ORGB_ERR_INVALID_ARG, "config_dir is empty");
    }

    std::lock_guard<std::mutex> lock(g_state_mutex);
    if(g_state == State::Running)
    {
        return fail(ORGB_ERR_ALREADY_INIT, "openrgb is already initialised");
    }
    if(g_state == State::ShutDown)
    {
        return fail(ORGB_ERR_NOT_INIT, "openrgb was shut down; it cannot be restarted in this process");
    }

    std::filesystem::path dir(config_dir);
    std::filesystem::create_directories(dir);

    /* ResourceManager's constructor reads and writes OpenRGB.json and the log directory of the
     * *default* location (XDG_CONFIG_HOME or ~/.config/OpenRGB) before SetConfigurationDirectory
     * can run. That is the user's own OpenRGB configuration, so point the constructor at a
     * scratch directory first, restore the environment, then switch to the requested one. */
    char scratch_tmpl[] = "/tmp/orgb-sys-XXXXXX";
    char* scratch = mkdtemp(scratch_tmpl);
    if(!scratch)
    {
        return fail(ORGB_ERR_INTERNAL, "mkdtemp failed");
    }
    const char* old_xdg_c = getenv("XDG_CONFIG_HOME");
    std::string old_xdg   = old_xdg_c ? old_xdg_c : "";
    bool        had_xdg   = old_xdg_c != nullptr;
    setenv("XDG_CONFIG_HOME", scratch, 1);

    ResourceManager* rm = nullptr;
    try
    {
        rm = ResourceManager::get();
    }
    catch(...)
    {
        if(had_xdg) setenv("XDG_CONFIG_HOME", old_xdg.c_str(), 1); else unsetenv("XDG_CONFIG_HOME");
        std::error_code ec;
        std::filesystem::remove_all(scratch, ec);
        throw;
    }
    if(had_xdg) setenv("XDG_CONFIG_HOME", old_xdg.c_str(), 1); else unsetenv("XDG_CONFIG_HOME");

    rm->SetConfigurationDirectory(dir);
    {
        std::error_code ec;
        std::filesystem::remove_all(scratch, ec);
    }

    /* Logging */
    nlohmann::json log_settings = rm->GetSettingsManager()->GetSettings("LogManager");
    log_settings["log_console"] = log_to_console != 0;
    if(log_level >= 0)
    {
        log_settings["loglevel"] = log_level > 6 ? 6 : log_level;
    }
    rm->GetSettingsManager()->SetSettings("LogManager", log_settings);
    LogManager::get()->Configure(log_settings, rm->GetConfigurationDirectory());

    DetectionManager::get()->RegisterDetectionCallback(detection_callback, nullptr);

    g_state = State::Running;
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_shutdown(void)
{
    ORGB_GUARD_BEGIN
    {
        std::lock_guard<std::mutex> lock(g_state_mutex);
        if(g_state != State::Running)
        {
            return fail(ORGB_ERR_NOT_INIT, "openrgb is not initialised");
        }
        g_state = State::ShutDown;
    }
    DetectionManager::get()->Cleanup();
    DetectionManager::get()->UnregisterDetectionCallback(detection_callback, nullptr);
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_set_settings(const char* key, const char* json)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    if(!key || !json)
    {
        return fail(ORGB_ERR_INVALID_ARG, "null argument");
    }
    nlohmann::json parsed = nlohmann::json::parse(json, nullptr, false);
    if(parsed.is_discarded())
    {
        return fail(ORGB_ERR_INVALID_ARG, "settings are not valid JSON");
    }
    ResourceManager::get()->GetSettingsManager()->SetSettings(key, parsed);
    return ORGB_OK;
    ORGB_GUARD_END
}

char* orgb_get_settings(const char* key)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING_PTR()
    if(!key)
    {
        g_last_error = "null key";
        return nullptr;
    }
    nlohmann::json j = get_json_settings(key);
    return dup_string(j.is_null() ? "{}" : j.dump());
    ORGB_GUARD_END_PTR
}

int orgb_save_settings(void)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    ResourceManager::get()->GetSettingsManager()->SaveSettings();
    return ORGB_OK;
    ORGB_GUARD_END
}

char* orgb_detectors(void)
{
    ORGB_GUARD_BEGIN
    /* Works before orgb_init(): the tables are filled by static initialisers. Without a
     * running instance the settings are not consulted (that would create ResourceManager and
     * with it OpenRGB's default configuration directory). */
    nlohmann::json ds = running() ? get_json_settings("Detectors") : nlohmann::json::object();
    std::string    out;
    for(const DetectorEntry& e : collect_detectors())
    {
        out += e.kind + "\t" + (e.default_enabled ? "1" : "0") + "\t" + (detector_enabled_now(ds, e) ? "1" : "0") + "\t" + clean(e.name) + "\n";
    }
    return dup_string(out);
    ORGB_GUARD_END_PTR
}

char* orgb_udev_rules(void)
{
    ORGB_GUARD_BEGIN
    /* The text orgb_print_udev_rules() prints, as a string: so the vendor and product ids of
     * every compiled-in device can be read without a session. */
    char*  buffer = nullptr;
    size_t size   = 0;
    FILE*  f      = open_memstream(&buffer, &size);
    if(!f)
    {
        g_last_error = "open_memstream failed";
        return nullptr;
    }
    DetectionManager::get()->WriteUdevRules(f);
    fclose(f);
    std::string out(buffer ? buffer : "", size);
    free(buffer);
    return dup_string(out);
    ORGB_GUARD_END_PTR
}

int orgb_print_udev_rules(void)
{
    ORGB_GUARD_BEGIN
    /* Like orgb_detectors(), this only reads tables filled by static initialisers. */
    DetectionManager::get()->PrintUdevRules();
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_set_detector_enabled(const char* name, int enabled)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    if(!name)
    {
        return fail(ORGB_ERR_INVALID_ARG, "null name");
    }
    bool known = false;
    for(const DetectorEntry& e : collect_detectors())
    {
        if(e.name == name)
        {
            known = true;
            break;
        }
    }
    if(!known)
    {
        return fail(ORGB_ERR_RANGE, std::string("no such detector: ") + name);
    }
    SettingsManager* sm = ResourceManager::get()->GetSettingsManager();
    nlohmann::json   ds = sm->GetSettings("Detectors");
    ds["detectors"][name] = enabled != 0;
    sm->SetSettings("Detectors", ds);
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_disable_all_detectors(void)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    SettingsManager* sm = ResourceManager::get()->GetSettingsManager();
    nlohmann::json   ds = sm->GetSettings("Detectors");
    for(const DetectorEntry& e : collect_detectors())
    {
        ds["detectors"][e.name] = false;
    }
    sm->SetSettings("Detectors", ds);
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_detect(void)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    DetectionManager::get()->BeginDetection();
    DetectionManager::get()->WaitForDetection();
    return ORGB_OK;
    ORGB_GUARD_END
}

char* orgb_devices(void)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING_PTR()
    ListGuard   guard;
    std::string out;
    auto&       list = guard.list();
    for(size_t i = 0; i < list.size(); i++)
    {
        describe(out, list[i], (uint32_t)i, g_registry.serial[list[i]]);
    }
    return dup_string(out);
    ORGB_GUARD_END_PTR
}

int orgb_set_active_mode(orgb_dev d, uint32_t mode)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    if(mode >= c->GetModeCount())
    {
        return fail(ORGB_ERR_RANGE, "mode index out of range");
    }
    c->SetActiveMode((int)mode);
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_set_mode_params(orgb_dev d, uint32_t mode, int64_t speed, int64_t brightness, int64_t direction,
                         int64_t color_mode, const uint32_t* colors, size_t n)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    if(mode >= c->GetModeCount())
    {
        return fail(ORGB_ERR_RANGE, "mode index out of range");
    }
    if(n > 0 && !colors)
    {
        return fail(ORGB_ERR_INVALID_ARG, "colors is null");
    }
    if(n > 0 && (n < c->GetModeColorsMin(mode) || n > c->GetModeColorsMax(mode)))
    {
        return fail(ORGB_ERR_RANGE, "number of mode colours outside the mode's min/max");
    }
    if(speed >= 0)
    {
        unsigned lo = c->GetModeSpeedMin(mode), hi = c->GetModeSpeedMax(mode);
        if(lo > hi) std::swap(lo, hi);
        if((uint64_t)speed < lo || (uint64_t)speed > hi) return fail(ORGB_ERR_RANGE, "speed outside the mode's min/max");
        c->SetModeSpeed(mode, (unsigned)speed);
    }
    if(brightness >= 0)
    {
        unsigned lo = c->GetModeBrightnessMin(mode), hi = c->GetModeBrightnessMax(mode);
        if(lo > hi) std::swap(lo, hi);
        if((uint64_t)brightness < lo || (uint64_t)brightness > hi) return fail(ORGB_ERR_RANGE, "brightness outside the mode's min/max");
        c->SetModeBrightness(mode, (unsigned)brightness);
    }
    if(direction >= 0)
    {
        c->SetModeDirection(mode, (unsigned)direction);
    }
    if(color_mode >= 0)
    {
        c->SetModeColorMode(mode, (unsigned)color_mode);
    }
    if(n > 0)
    {
        c->SetModeColorsCount(mode, (unsigned)n);
        for(size_t i = 0; i < n; i++)
        {
            c->SetModeColor(mode, (unsigned)i, colors[i]);
        }
    }
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_update_mode(orgb_dev d)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    c->UpdateMode();
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_run_mode(orgb_dev d, int64_t zone, uint32_t mode, int64_t speed, int64_t brightness, int64_t direction,
                  const uint32_t* colors, size_t n)
{
    if(zone < 0)
    {
        int set = orgb_set_mode_params(d, mode, speed, brightness, direction, -1, colors, n);
        if(set != ORGB_OK) return set;
    }
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    if(zone < 0)
    {
        c->SetActiveMode((int)mode);
        for(unsigned z = 0; z < c->GetZoneCount(); z++)
        {
            if(c->GetZoneModeCount(z) > 0 && c->GetZoneActiveMode(z) >= 0) c->SetZoneActiveMode(z, -1);
        }
        c->UpdateMode();
        return ORGB_OK;
    }
    if(zone >= c->GetZoneCount() || mode >= c->GetZoneModeCount((unsigned)zone))
    {
        return fail(ORGB_ERR_RANGE, "zone or mode index out of range");
    }
    unsigned z = (unsigned)zone;
    if(n > 0 && (!colors || n < c->GetZoneModeColorsMin(z, mode) || n > c->GetZoneModeColorsMax(z, mode)))
    {
        return fail(ORGB_ERR_RANGE, "number of mode colours outside the mode's min/max");
    }
    /* values outside the limits are left out by OpenRGB */
    if(speed >= 0) c->SetZoneModeSpeed(z, mode, (unsigned)speed);
    if(brightness >= 0) c->SetZoneModeBrightness(z, mode, (unsigned)brightness);
    if(direction >= 0) c->SetZoneModeDirection(z, mode, (unsigned)direction);
    if(n > 0) c->SetZoneModeColorsCount(z, mode, (unsigned)n);
    for(size_t i = 0; i < n; i++) c->SetZoneModeColor(z, mode, (unsigned)i, colors[i]);
    c->SetZoneActiveMode(z, (int)mode);
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_uses_sound(orgb_dev d, int *uses)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    auto *gpu = dynamic_cast<RGBController_ZotacV2GPU *>(c);
    *uses = gpu && gpu->UsesSound();
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_set_sound_level(orgb_dev d, uint32_t percent)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    if(auto *gpu = dynamic_cast<RGBController_ZotacV2GPU *>(c)) gpu->SetSoundLevel(percent);
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_set_custom_mode(orgb_dev d)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    /* Mirror RGBController::SetCustomMode's search so "no direct mode" is an error. */
    static const char* names[] = {"Direct", "Custom", "Static"};
    bool found = false;
    for(const char* n : names)
    {
        for(unsigned m = 0; m < c->GetModeCount() && !found; m++)
        {
            unsigned cm = c->GetModeColorMode(m);
            if(c->GetModeName(m) == n && (cm == MODE_COLORS_PER_LED || cm == MODE_COLORS_MODE_SPECIFIC))
            {
                found = true;
            }
        }
        if(found) break;
    }
    if(!found)
    {
        return fail(ORGB_ERR_UNSUPPORTED, "device has no Direct/Custom/Static per-LED mode");
    }
    c->SetCustomMode();
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_set_all_colors(orgb_dev d, uint32_t color)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    c->SetAllColors(color);
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_set_zone_color(orgb_dev d, uint32_t zone, uint32_t color)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    if(zone >= c->GetZoneCount())
    {
        return fail(ORGB_ERR_RANGE, "zone index out of range");
    }
    c->SetAllZoneColors((int)zone, color);
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_set_led_color(orgb_dev d, uint32_t led, uint32_t color)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    if(led >= c->GetLEDCount())
    {
        return fail(ORGB_ERR_RANGE, "LED index out of range");
    }
    c->SetColor(led, color);
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_set_colors(orgb_dev d, const uint32_t* colors, size_t n)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    if(n > 0 && !colors)
    {
        return fail(ORGB_ERR_INVALID_ARG, "colors is null");
    }
    WITH_DEVICE(d, c)
    if(n > c->GetLEDCount())
    {
        return fail(ORGB_ERR_RANGE, "more colours than LEDs");
    }
    for(size_t i = 0; i < n; i++)
    {
        c->SetColor((unsigned)i, colors[i]);
    }
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_set_zone_colors(orgb_dev d, uint32_t zone, const uint32_t* colors, size_t n)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    if(n > 0 && !colors)
    {
        return fail(ORGB_ERR_INVALID_ARG, "colors is null");
    }
    WITH_DEVICE(d, c)
    if(zone >= c->GetZoneCount())
    {
        return fail(ORGB_ERR_RANGE, "zone index out of range");
    }
    if(n > c->GetZoneLEDsCount(zone))
    {
        return fail(ORGB_ERR_RANGE, "more colours than LEDs in the zone");
    }
    unsigned start = c->GetZoneStartIndex(zone);
    for(size_t i = 0; i < n; i++)
    {
        c->SetColor(start + (unsigned)i, colors[i]);
    }
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_set_device_lock(orgb_lock_fn acquire, orgb_lock_fn release)
{
    ORGB_GUARD_BEGIN
    if((acquire == nullptr) != (release == nullptr))
    {
        return fail(ORGB_ERR_INVALID_ARG, "acquire and release come as a pair");
    }
    SetDeviceLockHooks(acquire, release);
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_update_leds(orgb_dev d)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    /* A mode with colours of its own ignores the LEDs' ones: hand them over, and send only a
       change, as such devices store what they get. */
    int mode = c->GetActiveMode();
    if(mode >= 0 && c->GetModeColorMode(mode) == MODE_COLORS_MODE_SPECIFIC && c->GetLEDCount() > 0)
    {
        bool changed = false;
        for(unsigned i = 0; i < c->GetModeColorsCount(mode); i++)
        {
            RGBColor want = c->GetColor(std::min(i, c->GetLEDCount() - 1));
            if(c->GetModeColor(mode, i) != want)
            {
                c->SetModeColor(mode, i, want);
                changed = true;
            }
        }
        if(changed) c->UpdateMode();
        return ORGB_OK;
    }
    c->UpdateLEDs();
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_wait_update(orgb_dev d)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    c->WaitForDeviceUpdate();
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_updating(orgb_dev d, int *updating)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    *updating = c->IsDeviceUpdating();
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_battery(orgb_dev d, int *percent, int *charging)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    bool plugged = false;
    auto *mouse = dynamic_cast<RGBController_RoccatKoneXPAir *>(c);
    *percent  = mouse ? mouse->GetBattery(&plugged) : -1;
    *charging = plugged;
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_away(orgb_dev d, int *away)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    auto *mouse = dynamic_cast<RGBController_RoccatKoneXPAir *>(c);
    *away = mouse && mouse->IsAway();
    return ORGB_OK;
    ORGB_GUARD_END
}

int orgb_resize_zone(orgb_dev d, uint32_t zone, uint32_t new_size)
{
    ORGB_GUARD_BEGIN
    REQUIRE_RUNNING()
    WITH_DEVICE(d, c)
    if(zone >= c->GetZoneCount())
    {
        return fail(ORGB_ERR_RANGE, "zone index out of range");
    }
    unsigned flags = c->GetZoneFlags(zone);
    if(!(flags & (ZONE_FLAG_MANUALLY_CONFIGURABLE_SIZE | ZONE_FLAG_MANUALLY_CONFIGURABLE_SIZE_EFFECTS_ONLY)))
    {
        return fail(ORGB_ERR_UNSUPPORTED, "zone is not resizable");
    }
    unsigned lo = c->GetZoneLEDsMin(zone), hi = c->GetZoneLEDsMax(zone);
    if(lo > hi) std::swap(lo, hi);
    if(new_size < lo || new_size > hi)
    {
        return fail(ORGB_ERR_RANGE, "size outside the zone's min/max");
    }
    c->ResizeZone((int)zone, (int)new_size);
    return ORGB_OK;
    ORGB_GUARD_END
}

} // extern "C"
