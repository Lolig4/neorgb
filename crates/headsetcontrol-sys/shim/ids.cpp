// What the C API of HeadsetControl does not tell: the USB ids of the devices it supports,
// from its own registry.  Reads nothing from hardware.
#include "device_registry.hpp"

#include <cstddef>
#include <cstdint>

struct neorgb_hsc_id {
    uint16_t vendor;
    uint16_t product;
    uint8_t serial; // also needs its USB serial port
};

extern "C" size_t neorgb_hsc_ids(neorgb_hsc_id* out, size_t room)
{
    auto& registry = headsetcontrol::DeviceRegistry::instance();
    registry.initialize();
    size_t total = 0;
    for (const auto& device : registry.getAllDevices()) {
        for (uint16_t product : device->getProductIds()) {
            if (out && total < room) {
                out[total] = { device->getVendorId(), product, static_cast<uint8_t>(device->usesSerialPort()) };
            }
            total++;
        }
    }
    return total;
}
