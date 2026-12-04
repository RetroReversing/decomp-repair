"""Generators for real_loop_unreduced (tests/module_diff.py): the module's test source (a `L: { ... } if (c) goto L;` loop and
`*(T *)(SYM + idx * K) = v;` table stores) mutated so the loop and store rewrites fire and decline; weight ladders are
spliced in for strip_weight_ladders."""
from . import common

SOURCE = common.test_constants("real_loop_unreduced")["SOURCE"]
EDITS = [
    ("        if (i < (u8) gCount) goto loop;", "        if (i < 3) goto loop;\n        if (i < (u8) gCount) goto loop;"), ("i += 1;", "if (i == 2) continue;\n            i += 1;"),
    ("i += 1;", "if (i == 2) break;\n            i += 1;"), ("        loop: {", "        loop:\n        {"), ("        loop: {", "        loop: if (i) {"),
    ("            i += 1;\n        }", "            i += 1;"), ("        loop: {", "        loop:"), ("goto loop", "goto other"), ("loop", "lp"),
    ("        if (i < (u8) gCount) goto loop;", "        if ((i < (u8) gCount) && prev) goto loop;"), ("        if (i < (u8) gCount) goto loop;", "        else goto loop;"),
    ("        if (i < (u8) gCount) goto loop;", "        while (i) goto loop;"), ("extern u8 gTable[];", "extern u8 gTable[];\nextern u8 gOther[];"),
    ("extern u8 gTable[];", "extern u8 *gTable;"), ("extern u8 gTable[];", "extern s32 gTable [ ] ;"), ("gTable + i * 8", "gTable + i"),
    ("*(s32 *)(gTable + ((prev & 0xFF) * 0x1A0))", "*(u8 *)(gTable + ((prev & 0xFF) * 0x1A0))"), ("(s32 *)(gTable + ((prev & 0xFF) * 0x1A0))", "(unsigned short *)(gTable + i)"),
    ("(s32 *)(gTable + ((prev & 0xFF) * 0x1A0))", "(f32 *)(gTable + prev)"), ("(s32 *)(gTable + ((prev & 0xFF) * 0x1A0))", "(s32 *)(gTable[0] + prev)"),
    ("                prev = i;", "                prev = i;\n                *(s32 *)(gTable + 12) = 1;"), ("                prev = i;", "                store_ptr = 1;"),
    ("                prev = i;", "                *(s32 *)(gTable + 16) = *(s32 *)(gTable + 20); *(s16 *)(gTable + 24) = 2;"),
    ("    i = 0;", "    do { do { i = 0; } while (0); } while (0);"), ("    i = 0;", "    do { i = 0; } while (0);"), ("    i = 0;", "    do { i = 0; } while (1);"),
    ("    i = 0;", "    do {\n        i = 0;\n    } while ( 0 ) ;"), ("    return prev;", "    do { return prev; } while (0);"), ("    i = 0;", "    do { do {"),
    ("s32 f", "static s32 f"), ("/* c */", ""), ("    i = 0;", "    i = 0; /* do { */"),
]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, rng.choice(["f"] * 19 + ["g"])]


def args3(rng):
    out = args(rng)
    return out + [rng.choice(["", "#define K 1"])] if rng.random() < .3 else out


FUNCTIONS = {
    "real_loop_unreduced.variants": args3,
    "real_loop_unreduced.loop_variants": args,
    "real_loop_unreduced.store_variants": args,
    "real_loop_unreduced.strip_weight_ladders": args,
}
