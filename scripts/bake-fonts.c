/*
 * Reproducible FreeType2 -> DLFA bitmap glyph atlas baker for DroidLinux Desktop (dl).
 *
 * Usage:
 *   bake-fonts <font-file> <pixel-height> <output.dlfa>
 *
 * Output binary format "DLFA" (little-endian):
 *   header (12 bytes): magic("DLFA"), pixel_h(u16), ascent(u16), line_h(u16), count(u16)
 *   table[count] (10 bytes each): w(u8), h(u8), left(i8), top(i8), adv(u8), pad(u8), off(u32)
 *   blob: tightly packed 8-bit grayscale alpha pixels (ASCII 0x20..=0x7E, 95 glyphs)
 */

#include <ft2build.h>
#include FT_FREETYPE_H

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define FIRST_CHAR 0x20
#define LAST_CHAR  0x7E
#define GLYPH_COUNT (LAST_CHAR - FIRST_CHAR + 1)

static void write_u16_le(FILE *fp, uint16_t v) {
    uint8_t b[2] = { (uint8_t)(v & 0xFF), (uint8_t)((v >> 8) & 0xFF) };
    fwrite(b, 1, 2, fp);
}

static void write_u32_le(FILE *fp, uint32_t v) {
    uint8_t b[4] = {
        (uint8_t)(v & 0xFF),
        (uint8_t)((v >> 8) & 0xFF),
        (uint8_t)((v >> 16) & 0xFF),
        (uint8_t)((v >> 24) & 0xFF),
    };
    fwrite(b, 1, 4, fp);
}

int main(int argc, char **argv) {
    if (argc != 4) {
        fprintf(stderr, "Usage: %s <font-file> <pixel-height> <output.dlfa>\n", argv[0]);
        return 2;
    }

    const char *font_path = argv[1];
    long pixel_h_long = strtol(argv[2], NULL, 10);
    const char *out_path = argv[3];
    if (pixel_h_long < 6 || pixel_h_long > 128) {
        fprintf(stderr, "ERROR: pixel height must be in [6, 128], got %ld\n", pixel_h_long);
        return 2;
    }
    uint16_t pixel_h = (uint16_t)pixel_h_long;

    FT_Library ft = NULL;
    if (FT_Init_FreeType(&ft) != 0) {
        fprintf(stderr, "ERROR: FT_Init_FreeType failed\n");
        return 1;
    }

    FT_Face face = NULL;
    if (FT_New_Face(ft, font_path, 0, &face) != 0) {
        fprintf(stderr, "ERROR: FT_New_Face failed for %s\n", font_path);
        FT_Done_FreeType(ft);
        return 1;
    }

    if (FT_Set_Pixel_Sizes(face, 0, pixel_h) != 0) {
        fprintf(stderr, "ERROR: FT_Set_Pixel_Sizes failed\n");
        FT_Done_Face(face);
        FT_Done_FreeType(ft);
        return 1;
    }

    /* Try to enable tabular numerals ('tnum') if desired via glyph selection fallback —
     * standard OpenType shaping is intentionally out of scope for the zero-dep ASCII baker.
     */
    long asc_raw = face->size->metrics.ascender >> 6;
    long lh_raw = face->size->metrics.height >> 6;
    uint16_t ascent = (uint16_t)(asc_raw > 0 ? asc_raw : pixel_h);
    uint16_t line_h = (uint16_t)(lh_raw > 0 ? lh_raw : pixel_h);

    typedef struct {
        uint8_t w, h;
        int8_t left, top;
        uint8_t adv;
        uint32_t off;
    } Entry;

    Entry entries[GLYPH_COUNT];
    memset(entries, 0, sizeof(entries));

    uint8_t *blob = NULL;
    size_t blob_len = 0;

    for (int i = 0; i < GLYPH_COUNT; i++) {
        FT_ULong ch = (FT_ULong)(FIRST_CHAR + i);
        if (FT_Load_Char(face, ch, FT_LOAD_RENDER | FT_LOAD_TARGET_NORMAL) != 0) {
            fprintf(stderr, "ERROR: FT_Load_Char failed for U+%04lX\n", ch);
            free(blob);
            FT_Done_Face(face);
            FT_Done_FreeType(ft);
            return 1;
        }
        FT_GlyphSlot g = face->glyph;
        unsigned int w = g->bitmap.width;
        unsigned int h = g->bitmap.rows;
        int left = g->bitmap_left;
        int top = g->bitmap_top;
        int adv = (int)((g->advance.x + 32) >> 6);

        if (w > 255 || h > 255 || left < -128 || left > 127 || top < -128 || top > 127 || adv < 0 || adv > 255) {
            fprintf(stderr, "ERROR: glyph U+%04lX out of DLFA bounds (w=%u h=%u left=%d top=%d adv=%d)\n",
                    ch, w, h, left, top, adv);
            free(blob);
            FT_Done_Face(face);
            FT_Done_FreeType(ft);
            return 1;
        }

        entries[i].w = (uint8_t)w;
        entries[i].h = (uint8_t)h;
        entries[i].left = (int8_t)left;
        entries[i].top = (int8_t)top;
        entries[i].adv = (uint8_t)adv;
        entries[i].off = (uint32_t)blob_len;

        size_t glyph_bytes = (size_t)w * (size_t)h;
        if (glyph_bytes > 0) {
            uint8_t *next = realloc(blob, blob_len + glyph_bytes);
            if (!next) {
                fprintf(stderr, "ERROR: out of memory\n");
                free(blob);
                FT_Done_Face(face);
                FT_Done_FreeType(ft);
                return 1;
            }
            blob = next;
            for (unsigned int y = 0; y < h; y++) {
                const uint8_t *src = g->bitmap.buffer + (ptrdiff_t)y * g->bitmap.pitch;
                memcpy(blob + blob_len + (size_t)y * w, src, w);
            }
            blob_len += glyph_bytes;
        }
    }

    FILE *fp = fopen(out_path, "wb");
    if (!fp) {
        fprintf(stderr, "ERROR: cannot open %s for writing\n", out_path);
        free(blob);
        FT_Done_Face(face);
        FT_Done_FreeType(ft);
        return 1;
    }

    fwrite("DLFA", 1, 4, fp);
    write_u16_le(fp, pixel_h);
    write_u16_le(fp, ascent);
    write_u16_le(fp, line_h);
    write_u16_le(fp, GLYPH_COUNT);
    for (int i = 0; i < GLYPH_COUNT; i++) {
        uint8_t row[6] = {
            entries[i].w,
            entries[i].h,
            (uint8_t)entries[i].left,
            (uint8_t)entries[i].top,
            entries[i].adv,
            0,
        };
        fwrite(row, 1, 6, fp);
        write_u32_le(fp, entries[i].off);
    }
    if (blob_len > 0) {
        fwrite(blob, 1, blob_len, fp);
    }

    int err = ferror(fp);
    fclose(fp);
    free(blob);
    FT_Done_Face(face);
    FT_Done_FreeType(ft);

    if (err) {
        fprintf(stderr, "ERROR: write failed for %s\n", out_path);
        return 1;
    }

    printf("Baked %s: pixel_h=%u ascent=%u line_h=%u glyphs=%d blob=%zu total=%zu bytes\n",
           out_path, pixel_h, ascent, line_h, GLYPH_COUNT, blob_len,
           (size_t)12 + (size_t)GLYPH_COUNT * 10 + blob_len);
    return 0;
}
