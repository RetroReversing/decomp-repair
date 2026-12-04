"""Generators for block_move_struct_assign (tests/module_diff.py): the three drafts of tests/test_block_move_struct_assign.py (the
tested copy, the aligned loop with a halfword tail, and the element-stepped pair of copies) with sizes, steps, locals and
tail words varied."""
import random

from modgen.common import mutate

TESTED = """extern char gBuffer[];
extern char gCopy[];

s32 *save(void) {
    s32 *var_a0;
    s32 *var_v1;
    void *temp_v0;

    prepare(gBuffer);
    if (ready() != 0) {
        var_v1 = gCopy;
        var_a0 = gBuffer;
        temp_v0 = gBuffer + 0x210;
        if (((s32) &gBuffer | (s32) &gCopy) & 3) {
            do {
                M2C_FIELD(var_v1, s32 *, 0) = M2C_UNALIGNED32(M2C_FIELD(var_a0, s32 *, 0));
                M2C_FIELD(var_v1, s32 *, 4) = M2C_UNALIGNED32(M2C_FIELD(var_a0, s32 *, 4));
                M2C_FIELD(var_v1, s32 *, 8) = M2C_UNALIGNED32(M2C_FIELD(var_a0, s32 *, 8));
                M2C_FIELD(var_v1, s32 *, 0xC) = M2C_UNALIGNED32(M2C_FIELD(var_a0, s32 *, 0xC));
                var_a0 += 0x10;
                var_v1 += 0x10;
            } while (var_a0 != temp_v0);
        } else {
            do {
                M2C_FIELD(var_v1, s32 *, 0) = (s32) M2C_FIELD(var_a0, s32 *, 0);
                M2C_FIELD(var_v1, s32 *, 4) = (s32) M2C_FIELD(var_a0, s32 *, 4);
                M2C_FIELD(var_v1, s32 *, 8) = (s32) M2C_FIELD(var_a0, s32 *, 8);
                M2C_FIELD(var_v1, s32 *, 0xC) = (s32) M2C_FIELD(var_a0, s32 *, 0xC);
                var_a0 += 0x10;
                var_v1 += 0x10;
            } while (var_a0 != temp_v0);
        }
        M2C_FIELD(var_v1, s32 *, 0) = M2C_UNALIGNED32(M2C_FIELD(var_a0, s32 *, 0));
        M2C_FIELD(var_v1, s32 *, 4) = M2C_UNALIGNED32(M2C_FIELD(var_a0, s32 *, 4));
        M2C_FIELD(var_v1, s32 *, 8) = M2C_UNALIGNED32(M2C_FIELD(var_a0, s32 *, 8));
    }
    return gBuffer;
}
"""

ALIGNED = """void copy(void *arg0, void *arg1) {
    s32 *var_a2;
    s32 *var_a3;
    s32 *temp_t0;

    var_a2 = arg0 + 8;
    var_a3 = arg1;
    temp_t0 = arg1 + 0x20;
    do {
        M2C_FIELD(var_a2, s32 *, 0) = (s32) M2C_FIELD(var_a3, s32 *, 0);
        M2C_FIELD(var_a2, s32 *, 4) = (s32) M2C_FIELD(var_a3, s32 *, 4);
        M2C_FIELD(var_a2, s32 *, 8) = (s32) M2C_FIELD(var_a3, s32 *, 8);
        M2C_FIELD(var_a2, s32 *, 0xC) = (s32) M2C_FIELD(var_a3, s32 *, 0xC);
        var_a3 += 0x10;
        var_a2 += 0x10;
    } while (var_a3 != temp_t0);
    M2C_FIELD(var_a2, s32 *, 0) = (s32) M2C_FIELD(var_a3, s32 *, 0);
    M2C_FIELD(var_a2, s16 *, 4) = (s16) M2C_FIELD(var_a3, s16 *, 4);
    use(arg0);
}
"""

STEPPED = """extern M2C_UNK D_FIRST;
extern M2C_UNK D_SECOND;

void load(void) {
    M2C_UNK sp10;
    M2C_UNK sp528;
    M2C_UNK *var_v0;
    M2C_UNK *var_v0_2;
    M2C_UNK *var_v1;
    M2C_UNK *var_v1_2;

    var_v1 = &sp10;
    var_v0 = &D_FIRST;
    do {
        M2C_FIELD(var_v1, s32 *, 0) = (s32) M2C_FIELD(var_v0, s32 *, 0);
        M2C_FIELD(var_v1, s32 *, 4) = (s32) M2C_FIELD(var_v0, s32 *, 4);
        M2C_FIELD(var_v1, s32 *, 8) = (s32) M2C_FIELD(var_v0, s32 *, 8);
        M2C_FIELD(var_v1, s32 *, 0xC) = (s32) M2C_FIELD(var_v0, s32 *, 0xC);
        var_v0 += 4;
        var_v1 += 4;
    } while (var_v0 != (&D_FIRST + 0x510));
    M2C_FIELD(var_v1, s32 *, 0) = (s32) M2C_FIELD(var_v0, s32 *, 0);
    M2C_FIELD(var_v1, s32 *, 4) = (s32) M2C_FIELD(var_v0, s32 *, 4);
    var_v1_2 = &sp528;
    var_v0_2 = &D_SECOND;
    do {
        M2C_FIELD(var_v1_2, s32 *, 0) = (s32) M2C_FIELD(var_v0_2, s32 *, 0);
        M2C_FIELD(var_v1_2, s32 *, 4) = (s32) M2C_FIELD(var_v0_2, s32 *, 4);
        M2C_FIELD(var_v1_2, s32 *, 8) = (s32) M2C_FIELD(var_v0_2, s32 *, 8);
        M2C_FIELD(var_v1_2, s32 *, 0xC) = (s32) M2C_FIELD(var_v0_2, s32 *, 0xC);
        var_v0_2 += 4;
        var_v1_2 += 4;
    } while (var_v0_2 != (&D_SECOND + 0x510));
    M2C_FIELD(var_v1_2, s32 *, 0) = (s32) M2C_FIELD(var_v0_2, s32 *, 0);
    M2C_FIELD(var_v1_2, s32 *, 4) = (s32) M2C_FIELD(var_v0_2, s32 *, 4);
    use(&sp10, &sp528);
}
"""

TESTED_EDITS = [("0x210", "0x110"), ("0x210", "0x211"), ("0x210", "0x10"), ("& 3)", "& 7)"), ("var_a0 += 0x10;", "var_a0 += 0x8;"), ("var_v1 += 0x10;", "var_v1 += 0x20;"),
                ("} while (var_a0 != temp_v0);", "} while (var_a0 != var_v1);"), ("        M2C_FIELD(var_v1, s32 *, 8) = M2C_UNALIGNED32(M2C_FIELD(var_a0, s32 *, 8));\n    }\n",
                 "    }\n"), ("return gBuffer;", "return var_v1;"), ("var_v1 = gCopy;", "var_v1 = gCopy; var_v1 = gCopy;"), ("(s32) M2C_FIELD(var_a0, s32 *, 0);", "(s16) M2C_FIELD(var_a0, s16 *, 0);"),
                ("temp_v0 = gBuffer + 0x210;", "temp_v0 = gCopy + 0x210;"), ("} else {", "} else {\n            g();"), ("M2C_UNALIGNED32(M2C_FIELD(var_a0, s32 *, 0xC))", "M2C_UNALIGNED16(M2C_FIELD(var_a0, s32 *, 0xC))"),
                ("s32 *var_a0;", "s32 var_a0;"), ("0xC)", "012)")]
ALIGNED_EDITS = [("var_a3 += 0x10;", "var_a3 += 0x8;"), ("use(arg0);", "use(var_a2);"), ("    M2C_FIELD(var_a2, s16 *, 4) = (s16) M2C_FIELD(var_a3, s16 *, 4);\n", ""),
                 ("arg1 + 0x20", "arg1 + 0x30"), ("arg1 + 0x20", "arg1 + 0x21"), ("var_a2 = arg0 + 8;", "var_a2 = arg0;"), ("var_a3 = arg1;", "var_a3 = arg1 + 4;"),
                 ("s16 *, 4) = (s16) M2C_FIELD(var_a3, s16 *, 4)", "s16 *, 4) = (s16) M2C_FIELD(var_a3, s32 *, 4)"), ("} while (var_a3 != temp_t0);", "} while (var_a3 != 0x20);"),
                 ("    M2C_FIELD(var_a2, s32 *, 0) = (s32) M2C_FIELD(var_a3, s32 *, 0);\n    M2C_FIELD(var_a2, s16", "    M2C_FIELD(var_a2, s16"),
                 ("(s32) M2C_FIELD(var_a3, s32 *, 0xC)", "(s32) M2C_FIELD(var_a3, s32 *, 0x10)"), ("s32 *var_a2;", "s32 var_a2;"), ("arg0 + 8", "&sp10"),
                 ("    use(arg0);", "    *(s32 *)var_a2 = *(s32 *)var_a3;\n    use(arg0);"), ("var_a2 = arg0 + 8;", "var_a3 = arg1;\n    var_a2 = arg0 + 8;"), ("0x20;", "0x020;")]
STEPPED_EDITS = [("0x510", "0x500"), ("0x510", "0x511"), ("var_v0 += 4;", "var_v0 += 8;"), ("var_v1 += 4;", "var_v1 += 16;"), ("M2C_UNK *var_v0;", "s32 var_v0;"),
                 ("M2C_UNK *var_v1;", "u8 *var_v1;"), ("use(&sp10, &sp528);", "use(&sp10, &sp528, var_v1);"), ("M2C_UNK sp10;", "s32 sp10;"), ("M2C_UNK sp10;", "u8 sp10;"),
                 ("use(&sp10, &sp528);", "use(sp10, &sp528);"), ("(&D_FIRST + 0x510)", "(var_v0 + 0x510)"), ("(&D_SECOND + 0x510)", "(&D_FIRST + 0x510)"),
                 ("    var_v1 = &sp10;\n    var_v0 = &D_FIRST;", "    var_v0 = &D_FIRST;\n    var_v1 = &sp10;"), ("M2C_UNK *var_v0_2;", "M2C_UNK *var_v0_2;\n    M2C_UNK *var_v1;")]


def args(rng):
    base, edits, name = rng.choice([(TESTED, TESTED_EDITS, "save"), (ALIGNED, ALIGNED_EDITS, "copy"), (STEPPED, STEPPED_EDITS, "load")])
    return [mutate(rng, base, edits, (0, 0, 0, 0, 1, 1, 2)), rng.choice([name] * 25 + ["other"])]


FUNCTIONS = {"block_move_struct_assign.variants": args}
