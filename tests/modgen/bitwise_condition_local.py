"""Generators for bitwise_condition_local (tests/module_diff.py): `if ((narrow cast) < K) & (flag != 2))` conditions as m2c writes them."""
from . import common

CASTS = ["(s16) temp_v0", "((s16) temp_v0)", "(u8) x", "((u8) x)", "( s16 ) y", "((s8) var_a1)"]
FLAGS = ["D_800FFC70 != 2", "flag", "(D_800FFC70 != 2)", "g(1)", "z = 1", "z++", "q == 3"]


def cond(rng):
    c = f"({rng.choice(CASTS)}) {rng.choice(['<', '>=', '=='])} {rng.choice(['0xA0', '5', '0'])}" if rng.random() < .85 else f"{rng.choice(CASTS)}"
    f = rng.choice(FLAGS)
    a, b = (c, f) if rng.random() < .7 else (f, c)
    op = rng.choice(["&"] * 12 + ["&&", "|", "& &"])
    shape = rng.random()
    if shape < .6:
        return f"(({a}) {op} ({b}))"
    if shape < .8:
        return f"({a}) {op} ({b})"
    return f"{a} {op} {b}"


def source(rng, name):
    stmts = []
    for _ in range(rng.randint(1, 3)):
        k = rng.random()
        indent = rng.choice(["    ", "    ", "\t", ""])
        if k < .7:
            body = rng.choice(["{ *p = 0xA0; var_a1 = 0xA0; }", "{ var_a1 = 5; }", "{ q = 1; }", "x = 1;", "{ *p = 1; }", "{ var_a1 = 2; q == 3; }"])
            stmts.append(f"{indent}if ({cond(rng)}) {body}")
        elif k < .8:
            stmts.append("    if (var_a1 == 0x1E0) { g(2); }")
        elif k < .9:
            stmts.append("    " + common.c_text(rng, 5))
        else:
            stmts.append(rng.choice(["    /* if (((s16) a) & (b)) { } */", "    volatile int w;", "#if 1\n    x = 1;\n#endif"]))
    decls = "    s32 var_a1;\n    s32 q;\n" if rng.random() < .8 else "    s32 q;\n"
    if rng.random() < .15:
        decls += "    s32 cond_temp_v0;\n"
    return f"s32 {name}(s32 temp_v0, s32 *p) {{\n{decls}" + "\n".join(stmts) + "\n    return var_a1;\n}\n"


def args(rng):
    name = rng.choice(["f", "func_8001"])
    return [source(rng, name), name if rng.random() < .95 else "nope"]


FUNCTIONS = {"bitwise_condition_local.variants": args}
