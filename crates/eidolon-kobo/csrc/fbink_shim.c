/*
 * ABI-safe C wrapper over FBInk for Eidolon on Kobo Sage (Allwinner B300 Sunxi).
 *
 * Isolates C bitfields in FBInkConfig and FBInkState from Rust FFI so struct
 * layout differences across ARM compilers can never corrupt EPDC parameters.
 */

#include <stdbool.h>
#include <stdint.h>
#include <string.h>

#include "fbink.h"

typedef struct {
    uint32_t view_width;
    uint32_t view_height;
    uint32_t screen_dpi;
    uint8_t is_sunxi;
    uint8_t is_kobo;
    uint8_t bpp;
    uint8_t _pad;
    char device_name[32];
} EidolonFbInfo;

static FBInkConfig make_cfg(uint8_t mode_code) {
    FBInkConfig cfg = { 0 };
    cfg.is_quiet = true;
    cfg.ignore_alpha = true;
    cfg.no_refresh = false;

    /* 0 = FastA2, 1 = FastDu, 2 = PartialGray (GL16), 3 = FullClear (GC16 flash) */
    switch (mode_code) {
        case 0:
            cfg.wfm_mode = WFM_A2;
            cfg.is_flashing = false;
            break;
        case 1:
            cfg.wfm_mode = WFM_DU;
            cfg.is_flashing = false;
            break;
        case 2:
            cfg.wfm_mode = WFM_GL16;
            cfg.is_flashing = false;
            break;
        case 3:
        default:
            cfg.wfm_mode = WFM_GC16;
            cfg.is_flashing = true;
            break;
    }
    return cfg;
}

int eidolon_fbink_open(EidolonFbInfo* out_info) {
    int fbfd = fbink_open();
    if (fbfd < 0) {
        return fbfd;
    }

    FBInkConfig cfg = make_cfg(2);
    int rv = fbink_init(fbfd, &cfg);
    if (rv < 0) {
        fbink_close(fbfd);
        return rv;
    }

    FBInkState st = { 0 };
    fbink_get_state(&cfg, &st);
    if (st.is_sunxi) {
        /* Lock Portrait (UR) on Kobo Sage Sunxi so gyro drift cannot scramble layout. */
        int r_rota = fbink_sunxi_ntx_enforce_rota(fbfd, FORCE_ROTA_UR, &cfg);
        (void) r_rota;
        fbink_get_state(&cfg, &st);
    }

    if (out_info != NULL) {
        memset(out_info, 0, sizeof(*out_info));
        out_info->view_width = st.view_width;
        out_info->view_height = st.view_height;
        out_info->screen_dpi = st.screen_dpi;
        out_info->is_sunxi = st.is_sunxi ? 1 : 0;
        out_info->is_kobo = 1;
        out_info->bpp = (uint8_t) st.bpp;
        strncpy(out_info->device_name, st.device_name, sizeof(out_info->device_name) - 1);
    }

    return fbfd;
}

int eidolon_fbink_close(int fbfd) {
    return fbink_close(fbfd);
}

int eidolon_fbink_blit_gray8(
    int fbfd,
    const uint8_t* pixels,
    int width,
    int height,
    size_t len,
    int16_t x_off,
    int16_t y_off,
    uint8_t mode_code
) {
    FBInkConfig cfg = make_cfg(mode_code);
    int rv = fbink_print_raw_data(fbfd, pixels, width, height, len, x_off, y_off, &cfg);
    if (rv >= 0 && mode_code == 3) {
        /* Fence full-clearing flashes so subsequent fast updates do not race. */
        fbink_wait_for_complete(fbfd, LAST_MARKER);
    }
    return rv;
}

int eidolon_fbink_full_refresh(int fbfd, uint32_t width, uint32_t height) {
    FBInkConfig cfg = make_cfg(3);
    int rv = fbink_refresh(fbfd, 0, 0, width, height, &cfg);
    if (rv >= 0) {
        fbink_wait_for_complete(fbfd, LAST_MARKER);
    }
    return rv;
}
