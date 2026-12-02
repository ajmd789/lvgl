#include <lvgl/lvgl.h>
#include <stdint.h>

// One descriptor per field. Pixel data lives in flash alongside the firmware.
// The background image is the parent so one visibility flag switches the dial.
enum { FACE, TEMP_TENS, TEMP_ONES, TEMP_DECIMAL, HOUR_TENS, HOUR_ONES, COLON,
       MIN_TENS, MIN_ONES, RH_HUNDREDS, RH_TENS, RH_ONES, MONTH_TENS,
       MONTH_ONES, DAY_TENS, DAY_ONES, WEEKDAY, SLOT_COUNT };

static struct {
    lv_obj_t *obj;
    lv_img_dsc_t image;
    const uint8_t *bank;
    uint8_t variants;
} slots[SLOT_COUNT];

static void select_tile(unsigned id, unsigned tile)
{
    lv_img_dsc_t *image = &slots[id].image;
    if (tile >= slots[id].variants) return;
    const uint8_t *pixels = slots[id].bank + tile * image->data_size;
    if (pixels == image->data) return;
    lv_img_cache_invalidate_src(image);
    image->data = pixels;
    lv_img_set_src(slots[id].obj, image);
}

void solstice_reading(int temp, int fraction, int rh)
{
    // Tile 10 is a dash, tile 11 is blank. RH is shown to the nearest percent.
    select_tile(TEMP_TENS, temp < 0 ? 10 : temp < 10 ? 11 : temp / 10);
    select_tile(TEMP_ONES, temp < 0 ? 10 : temp % 10);
    select_tile(TEMP_DECIMAL, temp < 0 ? 10 : fraction);
    select_tile(RH_HUNDREDS, rh < 100 ? 11 : 1);
    select_tile(RH_TENS, rh < 0 ? 10 : rh < 10 ? 11 : rh / 10 % 10);
    select_tile(RH_ONES, rh < 0 ? 10 : rh % 10);
}

void solstice_clock(unsigned month, unsigned day, unsigned weekday,
                    unsigned hour, unsigned minute)
{
    select_tile(HOUR_TENS, hour / 10);
    select_tile(HOUR_ONES, hour % 10);
    select_tile(MIN_TENS, minute / 10);
    select_tile(MIN_ONES, minute % 10);
    select_tile(MONTH_TENS, month / 10);
    select_tile(MONTH_ONES, month % 10);
    select_tile(DAY_TENS, day / 10);
    select_tile(DAY_ONES, day % 10);
    select_tile(WEEKDAY, weekday);
}

lv_obj_t *solstice_create(const uint8_t *pack)
{
    lv_obj_t *screen = lv_scr_act();
    for (unsigned id = 0; id < SLOT_COUNT; ++id) {
        // Each 12-byte record precedes the pixel banks (see draw.py).
        const uint8_t *rec = pack + id * 12;
        uint32_t offset = rec[8] | (rec[9] << 8) | (rec[10] << 16) | ((uint32_t)rec[11] << 24);
        slots[id].bank = pack + offset;
        slots[id].variants = rec[4];
        slots[id].obj = lv_img_create(id == FACE ? screen : slots[FACE].obj);
        lv_img_dsc_t *image = &slots[id].image;
        image->header.cf = LV_IMG_CF_TRUE_COLOR;
        image->header.w = rec[2];
        image->header.h = rec[3];
        image->data_size = (uint32_t)rec[2] * rec[3] * 2;
        select_tile(id, id == COLON ? 10 : 0);
        lv_obj_set_pos(slots[id].obj, rec[0], rec[1]);
    }
    solstice_reading(-1, 0, -1);
    return slots[FACE].obj;
}
