"""Generators for arm_symbol_copy_tail (tests/module_diff.py): the module's own test source (an if/else whose arms each set a
value variable and a source pointer to a symbol, followed by the merged copy tail), with tails, record layouts, macro and
variable use mutated."""
from . import common

SOURCE = '''#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern void *gList;
extern s32 gFlag;
extern s32 gA;
extern s32 gB;
extern s32 gOut;
typedef struct {
    char pad0[0x4];
    s32 m4;
    s32 m8;
} Rec;

s32 f(s32 arg0) {
    s32 *src;
    s32 first;
    void *cmd;

    if (gFlag == 0) {
        cmd = gList;
        gList += 8;
        M2C_FIELD(cmd, s32 *, 0) = 1;
        first = gA;
        src = &gA;
    } else {
        cmd = gList;
        gList += 8;
        M2C_FIELD(cmd, s32 *, 0) = 2;
        first = gB;
        src = &gB;
    }
    M2C_FIELD(&gOut, s32 *, 0) = first;
    M2C_FIELD(&gOut, s32 *, 4) = (s32) (((Rec *) src)->m4);
    M2C_FIELD(&gOut, s32 *, 8) = (s32) (((Rec *) src)->m8);
    return arg0;
}
'''

EDITS = [("#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n", ""),
         ("    char pad0[0x4];\n", "    char pad0[0x04];\n"), ("    char pad0[0x4];\n", "    char pad0[010];\n"),
         ("    char pad0[0x4];\n", "    u8 pad0[4];\n    s16 h;\n"), ("    s32 m4;\n", "    s32 *m4;\n"), ("    s32 m4;\n", "    foo m4;\n"),
         ("m8", "m12"), ("    return arg0;", "    first = 3;\n    return arg0;"), ("    return arg0;", "    return first;"),
         ("        first = gB;\n", ""), ("        src = &gB;", "        src = gB;"), ("        src = &gB;", "        src = &gC;"),
         ("        first = gB;\n        src = &gB;", "        src = &gB;\n        first = gB;"),
         ("    M2C_FIELD(&gOut, s32 *, 4)", "    gOut2 = 1;\n    M2C_FIELD(&gOut, s32 *, 4)"),
         ("    return arg0;", "    if (arg0) { return 1; }\n    return arg0;"),
         ("(((Rec *) src)->m4)", "(((Other *) src)->m4)"), ("(((Rec *) src)->m4)", "src->m4"),
         ("    s32 *src;\n", "    s32 *src;\n    s32 other;\n"), ("    } else {", "    } else if (arg0) {"),
         ("    } else {", "    } else {\n        x = 1;"), ("M2C_FIELD(&gOut, s32 *, 0) = first;", "M2C_FIELD(&gOut, s32 *, 0) = first + 1;"),
         ("        gList += 8;\n        M2C_FIELD(cmd, s32 *, 0) = 2;", "        gList += 8;\n        M2C_FIELD(cmd, s32 *, 0) = 2; use(&src);"),
         ("typedef struct {", "typedef struct Foo {"), ("} Rec;", "} Rec2;"), ("  s32 m8;", "    s32 m8; s32 m8;")]


def variants(rng):
    src = SOURCE if rng.random() < .95 else common.c_text(rng, 12)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, "f" if rng.random() < .97 else "g"]


FUNCTIONS = {"arm_symbol_copy_tail.variants": variants}
