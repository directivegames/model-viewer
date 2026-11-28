// C entry points over basist::ktx2_transcoder. No C++ exception or
// allocation escapes: every function catches and returns a status code.

#include <cstdint>
#include <mutex>

#include "transcoder/basisu_transcoder.h"

namespace {

void init_once() {
    static std::once_flag flag;
    std::call_once(flag, [] { basist::basisu_transcoder_init(); });
}

}  // namespace

extern "C" {

// Status codes shared with src/lib.rs.
enum : int32_t {
    MV_OK = 0,
    MV_NOT_KTX2 = 1,
    MV_HDR = 2,
    MV_START_FAILED = 3,
    MV_BUFFER_TOO_SMALL = 4,
    MV_TRANSCODE_FAILED = 5,
    MV_EXCEPTION = 6,
};

// Reads the size of mip level 0.
int32_t mv_ktx2_info(const uint8_t* data, uint32_t size, uint32_t* width, uint32_t* height) {
    try {
        init_once();
        basist::ktx2_transcoder t;
        if (!t.init(data, size)) return MV_NOT_KTX2;
        if (t.is_hdr()) return MV_HDR;
        *width = t.get_width();
        *height = t.get_height();
        return MV_OK;
    } catch (...) {
        return MV_EXCEPTION;
    }
}

// Transcodes mip level 0 (layer 0, face 0) to RGBA8 in raster order.
int32_t mv_ktx2_rgba(const uint8_t* data, uint32_t size, uint8_t* out, uint64_t out_size) {
    try {
        init_once();
        basist::ktx2_transcoder t;
        if (!t.init(data, size)) return MV_NOT_KTX2;
        if (t.is_hdr()) return MV_HDR;
        if (!t.start_transcoding()) return MV_START_FAILED;
        const uint64_t pixels = uint64_t(t.get_width()) * t.get_height();
        if (out_size < pixels * 4 || pixels > UINT32_MAX) return MV_BUFFER_TOO_SMALL;
        if (!t.transcode_image_level(0, 0, 0, out, uint32_t(pixels),
                                     basist::transcoder_texture_format::cTFRGBA32)) {
            return MV_TRANSCODE_FAILED;
        }
        return MV_OK;
    } catch (...) {
        return MV_EXCEPTION;
    }
}

}  // extern "C"
