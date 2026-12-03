"""Generators for flag_web_narrow: the module test's loop flags (reused name, alone), edited (types, reads, writes, tests)."""
from . import common

K = common.test_constants("flag_web_narrow")
REUSED, ALONE = K["REUSED"], K["ALONE"]
KEPT = REUSED.replace("      emit(i);\n    }\n    i += 1;", "      emit(i);\n    }\n    if (i == 3)\n    {\n      goto next;\n    }\n    next:\n    i += 1;")
EDITS = [
    ("register s32 flag;", "s32 flag;"), ("register s32 flag;", "register u32 flag;"), ("register s32 flag;", "unsigned int flag;"), ("register s32 flag;", "register signed int flag;"),
    ("register s32 flag;", "volatile s32 flag;"), ("register s32 flag;", "s32 *flag;"), ("register s32 flag;", "u8 flag;"), ("register s32 flag;", "register short flag;"), ("register s32 flag;", "s32  flag;"),
    ("s32 flag;", "u16 flag;"), ("s32 flag;", "s8 flag;"), ("s32 flag;", "unsigned short flag;"), ("flag = 1;", "flag = 200;"), ("flag = 1;", "flag = 1u;"), ("flag = 1;", "flag += 1;"),
    ("flag = 1;", "flag++;"), ("flag = 1;", "flag = 127;"), ("flag = 1;", "flag = 128;"), ("if (!flag)", "if (flag)"), ("if (!flag)", "if (flag > 1)"), ("if (!flag)", "if (flag && i)"),
    ("if (!flag)", "if (i && flag)"), ("if (!flag)", "if (flag != 0)"), ("if (flag == 0)", "if (flag == 2)"), ("if (flag == 0)", "if (&flag)"), ("flag = total - i;", "flag = 5;"),
    ("flag = total - i;", "flag = total;"), ("emit(flag);", "emit(&flag);"), ("emit(flag);", "emit(flag + 1);"), ("emit(flag);", "emit(flag > 2);"), ("flag = 0;", "flag = 0u;"),
    ("flag = 0;", "flag = -1;"), ("flag = 0;", "flag = 0; flag = 0;"), ("  s32 i;", "  s32 i, j;"), ("void f(void)", "void g(void)"), ("void f(void)", "void f(s32 flag)"),
    ("i += 1;", "flag = i;"), ("{\n  register", "{\n  s32 other;\n  register"), ("step();", "step(flag);"), ("step(table[i]);", "flag = 0; step(table[i]);"),
]


def args(rng):
    base, name = rng.choice([(REUSED, "f"), (REUSED, "f"), (KEPT, "f"), (ALONE, "g")])
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .05:
        name = "missing"
    if "void g(void)" in src and base is REUSED:
        name = "g"
    return [src, name]


FUNCTIONS = {"flag_web_narrow.variants": args}
