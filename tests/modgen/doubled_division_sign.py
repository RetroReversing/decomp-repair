"""Generators for doubled_division_sign (tests/module_diff.py): m2c's doubled sign correction after a division by a constant."""
from modgen.common import mutate

DRAFT = '''s32 func_roll();

void func_spawn(void *arg0) {
    s32 temp_a0;
    s32 temp_hi;
    s32 temp_ret;
    s32 temp_v0;

    temp_ret = func_roll();
    temp_v0 = temp_ret;
    temp_hi = temp_ret / 3;
    temp_a0 = (temp_hi - (temp_v0 >> 0x1F)) * 3;
    (*(s16 *)((s8 *)arg0 + 0x6A)) = (s16) ((*(u16 *)((s8 *)arg0 + 0x3A)) + (temp_v0 - ((temp_hi - (temp_v0 >> 0x1F)) * 3)));
    (*(s32 *)((s8 *)arg0 + 0x1C)) = func_roll(((temp_hi - (temp_v0 >> 0x1F)) * 3), temp_hi);
}
'''

INLINE = 'void func_spawn(s32 x, s32 *out) {\n    *out = x - ((((x / 5)) - (x >> 31)) * 5);\n}\n'
INLINE2 = 'void func_spawn(s32 x, s32 *out) {\n    *out = x - (((x / 5) - (x >> 31)) * 5);\n    *out += (((x / 5) - (x >> 31)) * 5);\n}\n'

EDITS = [("/ 3;", "/ 4;"), ("/ 3;", "/ 0x7;"), ("/ 3", "/ 010"), ("* 3", "* 3U"), ("0x1F", "31"), ("0x1F", "0x1f"), ("0x1F", "0x1E"),
         ("s32 func_roll();", "s32 func_roll(s32, s32);"), ("temp_ret = func_roll();", "temp_ret = other();"),
         ("temp_v0 = temp_ret;", "temp_v0 = arg0;"), ("temp_hi = temp_ret / 3;", "temp_hi = temp_ret / 3;\n    temp_hi = temp_v0 / 3;"),
         ("(temp_v0 >> 0x1F)", "((s32) temp_v0 >> 0x1F)"), ("temp_ret / 3", "temp_v0 / 3"), ("* 3)));", "* 0x3)));"),
         ("func_roll(((temp_hi", "func_roll(temp_a0, ((temp_hi"), ("    temp_a0 = (", "    temp_a0 = func_roll(1) + ("),
         ("func_roll(((temp_hi - (temp_v0 >> 0x1F)) * 3), temp_hi)", "func_roll(temp_hi * 3, temp_hi)"),
         ("func_roll();", "func_roll(temp_hi);"), ("temp_a0 = (temp_hi", "temp_a0 = 3 * (temp_hi"), ("func_spawn", "func_other"),
         ("    s32 temp_a0;\n", ""), ("s32 temp_hi;", "s32 temp_hi, temp_x;"), ("temp_ret / 3;", "temp_ret / 3;\n    temp_x = temp_hi * 3;"),
         ("(*(s32 *)((s8 *)arg0 + 0x1C))", "func_roll(temp_a0);\n    (*(s32 *)((s8 *)arg0 + 0x1C))")]
INLINE_EDITS = [("/ 5", "/ 6"), ("/ 5", "/ 8"), ("x - ", "x + "), ("* 5", "* 6"), ("31", "0x1F"), ("(x >> 31)", "((s32) x >> 31)"), ("(x / 5)", "((s32) x / 5)"),
                ("s32 x", "s32 x, s32 y"), ("void func_spawn(", "#ifdef A\nvoid func_spawn(")]

HEADERS = ["", "", "", "int func_roll(int, int);\n", "s32 func_roll(void);", "/* func_roll(1) */ s32 other(s32);", "extern s32 func_roll();"]


def args(rng):
    k = rng.random()
    if k < .7:
        src, edits = DRAFT, EDITS
    elif k < .85:
        src, edits = INLINE, INLINE_EDITS
    else:
        src, edits = INLINE2, INLINE_EDITS
    return [mutate(rng, src, edits, (0, 0, 1, 1, 2, 3)), rng.choice(["func_spawn"] * 12 + ["nope"]), rng.choice(HEADERS)]


FUNCTIONS = {"doubled_division_sign.variants": args}
