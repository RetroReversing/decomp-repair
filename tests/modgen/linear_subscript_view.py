"""Generators for linear_subscript_view: the module's own test sources (tables, row pointers, a record, a pointer global),
mutated so the rewrites fire most of the time and the Unknown/KeyError exits are reached too."""
from . import common

C = common.test_constants("linear_subscript_view")
SOURCES = [(C["SOURCE"], "load"), (C["ROWS"], "blit"), (C["COPY"], "grab")]
EDITS = [
    ("which * 0xE0", "which * 0x70"), ("i * 0x10", "i * 0x20"), ("j * 2", "j << 1"), ("0x1C", "0x20"), ("base[i + 0x14]", "base[i + 0x15]"),
    ("base[i + 4] = 0;", "use(D_80100200);"), ("base[i + 4] = 0;", "base[i + 4] = 0; base[i + 6] = 1;"),
    ("which * 0x110", "which * 0x110 + 3"), ("i * 0x22", "i * 0x23"), ("        for (j = 0; j < 8; j++) {\n", "        i += 0;\n        for (j = 0; j < 8; j++) {\n"),
    ("(side << 12)", "(g_page << 12)"), ("off = side << 11;", "off = side * 0x800;"), ("dst = base + off;", "dst = base + off + 2;"),
    ("*((u16 *) (dst + j * 2))", "*(u16 *)(dst + j * 2)"), ("extern u8 D_80100100[];", "extern unsigned char D_80100100[];"),
    ("extern u8 D_80100000[];", "extern s8 D_80100000[];"), ("(5 * D_80100600) * 8", "(D_80100600 * 5) * 8"), ("0x2112", "0x2113"),
    ("0x2110 + off", "0x2110 + off + 0x20"), ("(j + y) * 0x280", "(j + y) * 0x500"), ("(i + x) * 2", "(i + x) * 4"),
    (" >> 21", " >> 20"), ("extern s32 D_80100400;", "extern u8 *D_80100400;"), ("u8 *src;", "u8 *src;\n    u8 *src2;"),
    ("s32 off;", "s32 off = 0;"), ("s32 x;", "s32 x = 3;"), ("<< 12", "<< 140"), ("* 0xE0", "* 0"), ("* 0x10", "* 010"),
    ("D_80100200[", "D_80100200 [ "), ("u8 *row;", "u8 *row;\n    s32 q;"), ("row = D_80100100 + which * 0xE0;", "row = D_80100100 + which * 0xE0; row += 1;"),
    ("j < 8", "j < 4"), ("D_80100100 +", "D_80100000 +"), ("u16 *)(dst", "u32 *)(dst"), ("s16 *", "u16 *"),
]


def args(rng):
    src, name = rng.choice(SOURCES)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < 0.03:
        src = src.replace(")", "", 1)
    return [src, name if rng.random() < 0.97 else "other"]


FUNCTIONS = {"linear_subscript_view.variants": args}
