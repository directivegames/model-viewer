/* C interface of libmv_quicklook.a, used by the Quick Look thumbnail
 * extension (platform/macos/quicklook/ThumbnailProvider.swift). */
#ifndef MV_QUICKLOOK_H
#define MV_QUICKLOOK_H

#include <stddef.h>
#include <stdint.h>

/* An image returned by mv_quicklook_render: RGBA8, premultiplied alpha,
 * sRGB, rows top to bottom, width * 4 bytes per row. */
typedef struct {
    uint32_t width;
    uint32_t height;
    uint8_t *pixels;
    size_t len;
} MvImage;

/* Results of mv_quicklook_render. */
enum {
    MV_OK = 0,
    MV_BAD_ARGUMENT = 1,
    MV_READ_FAILED = 2,
    MV_TOO_LARGE = 3,
    MV_LOAD_FAILED = 4,
    MV_PANIC = 5,
};

/* Renders a thumbnail of the .glb/.gltf file at `path` (UTF-8, NUL
 * terminated), at most max_size x max_size pixels (clamped to 16..1024).
 * On MV_OK, *out holds the image; release it with mv_quicklook_free.
 * On failure *out is left empty. Never throws or aborts. */
int32_t mv_quicklook_render(const char *path, uint32_t max_size, MvImage *out);

/* Releases an image from mv_quicklook_render and empties *image. Accepts an
 * empty image. */
void mv_quicklook_free(MvImage *image);

#endif
