"""Generators for global_store_counter_stage (tests/module_diff.py): the test's texture-strip blitter, mutated."""
from .common import mutate

SOURCE = """s32 blit(Img *img, s32 x0, s32 y0, s32 x1, s32 y1) {
    s32 rows;
    s32 texw;
    s32 n;
    s32 strip;
    s32 offset;

    rows = img->h;
    texw = img->w;
    offset = 0;
    D_80107890 = y0 << 2;
    switch (img->fmt) {
    case 16:
        while (rows > 0) {
            n = rows;
            if (texw * rows > 0x800) {
                n = 0x800 / texw;
            }
            GFX(0xF2000000, (n - 1) << 2);
            rows -= n;
            offset += texw * (n << 1);
        }
        break;
    case 32:
        while (rows >= 2) {
            s32 m;
            m = rows;
            if (texw * rows > 0x200) {
                m = 0x200 / texw;
                n = (m * 4); strip = n / x1;
            }
            GFX(0xF2000000, m << 2);
            rows -= m - 1;
            D_80107890 += strip;
        }
        break;
    }
    return texw;
}
"""

EDITS = [
    ("    offset = 0;\n", "    offset = n;\n"),
    ("D_80107890 = y0 << 2;", "D_80107890 = 0;"),
    ("D_80107890 = y0 << 2;", "D_80107890 = (0x10);"),
    ("D_80107890 = y0 << 2;", "D_80107890 = f(y0);"),
    ("D_80107890 = y0 << 2;", "D_80107890 = y0++;"),
    ("D_80107890 = y0 << 2;", "D_80107890 = 5 << 2;"),
    ("D_80107890 = y0 << 2;", "D_80107890 = texw * 3;"),
    ("D_80107890 = y0 << 2;", "D_80107890 = n + 1;"),
    ("n = (m * 4); strip = n / x1;", "n = (m * 4); strip = n / x1 + n;"),
    ("n = (m * 4); strip = n / x1;", "n = (m * 4);\n                strip = n / x1;"),
    ("n = (m * 4); strip = n / x1;", "n = m * 4; strip = (n) / x1;"),
    ("n = (m * 4); strip = n / x1;", "n = m * 4; n = n + 1; strip = n / x1;"),
    ("n = (m * 4); strip = n / x1;", "n = f(m); strip = n / x1;"),
    ("n = (m * 4); strip = n / x1;", "strip = x1;"),
    ("            s32 m;\n", "            u32 m;\n"),
    ("            s32 m;\n", "            s32 *m;\n"),
    ("            s32 m;\n", "            s32 m = 0;\n"),
    ("            s32 m;\n", "            s32 m;\n            s32 q;\n            q = m;\n"),
    ("        break;\n    case 32:", "        D_x = n;\n        break;\n    case 32:"),
    ("            rows -= m - 1;", "            rows -= m - 1;\n            n = 0;"),
    ("    s32 n;\n", "    unsigned n;\n"),
    ("    s32 n;\n", "    s32 n, k;\n"),
    ("    s32 n;\n", "    s32 *n;\n"),
    ("            n = rows;\n", "            rows = rows;\n            n = rows;\n"),
    ("    D_80107890 = y0 << 2;\n", "    D_80107890 = y0 << 2;\n    D_80107894 = y1 << 2;\n"),
    ("    D_80107890 = y0 << 2;\n", "    if (x0) {\n        D_80107890 = y0 << 2;\n    }\n"),
    ("while (rows > 0)", "do"),
    ("while (rows >= 2)", "for (;;)"),
    ("            D_80107890 += strip;\n", "            D_80107890 += strip;\n            D_80107890 = m;\n"),
    ("    case 32:", "    default:"),
    ("s32 blit(", "void blit("),
]


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["blit"] * 20 + ["f"])]


FUNCTIONS = {"global_store_counter_stage.variants": args}
