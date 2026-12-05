#pragma once
#include <stdint.h>

// 32×32 silhouette from option 5 of the supplied wheelchair reference.
// The high bit is the leftmost pixel.
static constexpr int WheelchairIconSize = 32;
static constexpr uint32_t WheelchairIcon[WheelchairIconSize] = {
    0x00000000, 0x00000000, 0x00000000, 0x3fc00000,
    0x3fc00000, 0x03c00000, 0x03c00000, 0x03c00000,
    0x03c00000, 0x03c00000, 0x03c00000, 0x03ffff00,
    0x03ffff00, 0x03ffff80, 0x03ffff80, 0x01ff83c0,
    0x03ffc3c0, 0x07c3e1e0, 0x0700e1e0, 0x0f00f0e0,
    0x0e1870f0, 0x0e3c70f0, 0x0e3c70f0, 0x0e1871f8,
    0x0f00f3fc, 0x0700e39c, 0x07c3e39c, 0x03ffc3fc,
    0x01ff81f8, 0x007e00f0, 0x00000000, 0x00000000,
};
