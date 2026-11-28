"""Generators for switch_default_if_repairs (tests/module_diff.py)."""
from . import common


def variants(rng):
    var = rng.choice(["var_v0", "ret", "x"])
    first = rng.choice(["0", "1", "-1", "0x10", "5U", "flag", "010", "a b"])
    second = rng.choice(["1", "0", "2", "0xFF", "other", "-3"])
    cond = rng.choice(["(D != 1) & (D != 0x10)", "!((D != 1) & (D != 0x10))", "a == b", "a >= 3", "a && b", "!(a)", "x < y", "f(x) > 1", "!(a) && b", "a ? b : c", ""])
    ind = rng.choice(["        ", "        ", "\t\t", "   "])
    lines = [f"{ind}{var} = {first};", f"{ind}if ({cond}) {{" if rng.random() < .95 else f"{ind}if {cond} {{", f"{ind}default:", f"{ind}{var} = {second};" if rng.random() < .95 else f"{ind}x = {second};",
             f"{ind}}}", f"{ind}break;"]
    body = "    switch (arg0) {\n    case 2:\n    case 3:\n" + "\n".join(lines) + "\n    }\n"
    if rng.random() < .1:
        body = body.replace("    }\n", "    }\n    g(%s);\n" % var)
    ret = f"    return {var};\n" if rng.random() < .95 else "    return 0;\n"
    decl = rng.choice([f"    s32 {var};\n\n"] * 6 + [f"    unsigned int {var};\n", "", f"    s32 {var} = 0;\n"])
    src = f"s32 f(s32 arg0) {{\n{decl}{body}{ret}}}\n"
    if rng.random() < .1:
        src = src.replace("    }\n    return", "    } /* x */\n    return")
    if rng.random() < .1:
        src += "\n" + common.c_text(rng, 5)
    if rng.random() < .1:
        src = src + src.replace("f(s32", "g(s32")
    return [src, rng.choice(["f"] * 9 + ["h"])]


FUNCTIONS = {"switch_default_if_repairs.variants": variants}
