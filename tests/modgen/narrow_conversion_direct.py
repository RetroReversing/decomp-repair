"""Generators for narrow_conversion_direct (tests/module_diff.py): the module's own test source (a float stored into a halfword
field through an int cast, then a masked flag update), mutated so casts, locals, addresses and later reads vary."""
from . import common

SOURCE = '''typedef int s32;
typedef short s16;
typedef float f32;
typedef struct { unsigned int flags; s16 a; s16 b; f32 f; } Rec;
s32 init(Rec *rec, Rec *obj, s32 n)
{
    s32 temp;
    s32 i;
    s32 j;
    for (i = 0; i < n; i++) {
        rec->a += i;
    }
    rec->a = (s16) ((s32) obj->f);
    rec->b = 0;
    temp = rec->flags & 3;
    rec->flags = temp | 0x8010;
    for (i = 0; i < n; i++) {
        rec->b += i;
    }
    return n;
}
'''

EDITS = [("    return n;", "    return n + j;"), ("    return n;", "    j = 0; use(&j);\n    return n;"),
         ("(s16) ((s32) obj->f)", "(u8) ((u32) obj->f)"), ("(s16) ((s32) obj->f)", "(short) ((int) obj->f)"),
         ("(s16) ((s32) obj->f)", "(s16) ((s32) obj->f) + (char) ((unsigned int) rec->f)"),
         ("(s16) ((s32) obj->f)", "(s16) ((f32) obj->f)"), ("    rec->b = 0;\n", "    rec->b = 0;\n    if (n) {\n"),
         ("    temp = rec->flags & 3;", "    temp = rec->flags | 3;"), ("rec->flags = temp | 0x8010;", "rec->flags = temp ^ 0x10;"),
         ("rec->flags = temp | 0x8010;", "rec->flags = j | 0x8010;"), ("    temp = rec->flags & 3;", "    temp = rec->other & 3;"),
         ("    s32 j;\n", "    s32 j;\n    u8 k;\n"), ("    s32 j;\n", "    s32 j, m;\n"), ("    s32 i;\n", "    u16 i;\n"),
         ("    rec->b = 0;\n", "    rec->b = 0;\n    j = 1;\n"), ("    s32 temp;\n", "    s32 temp;\n    s32 *p;\n"),
         ("    return n;", "    { s32 j; }\n    return n;"), ("    rec->b = 0;\n", "    rec->b = 0;\n    x = &i;\n"),
         ("    rec->a = (s16)", "    {\n    rec->a = (s16)"), ("(s16) ((s32)", "(s16) (  (  s32  )")]


def variants(rng):
    src = SOURCE if rng.random() < .93 else common.c_text(rng, 12)
    if src is SOURCE and rng.random() < .35:  # a second conversion
        src = src.replace("    rec->b = 0;", "    rec->b = (s16) ((s32) obj->f);\n    rec->b = 0;", 1)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, "init" if rng.random() < .96 else "other"]


FUNCTIONS = {"narrow_conversion_direct.variants": variants}
