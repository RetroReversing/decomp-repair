"""Generators for repair_source_view (tests/module_diff.py): functions with and without unconditional macro lines in their body."""
from . import common

DIRECTIVES = ["#define K 3", "#undef K", "  #  define M(x) ((x) + \\\n    1)", "#if X", "#include <a.h>", "#pragma once", "#define Z", "#line 5", "# error"]


def source(rng):
    pre = "".join(rng.choice(["int g;\n", "extern s32 q;\n", "/* c */\n", "#define A 1\n"]) for _ in range(rng.randint(0, 2)))
    if rng.random() < .08:
        pre += rng.choice(["class C;\n", "namespace n {}\n", "int C::x;\n"])
    n = rng.randint(0, 3)
    lines = []
    for _ in range(rng.randint(1, 4)):
        lines.append(rng.choice(["x = 1;", "if (a) { y = 2; }", "return 0;", common.c_text(rng, 4)]))
        if n and rng.random() < .6:
            lines.append(rng.choice(DIRECTIVES[:3] * 4 + (DIRECTIVES[3:] if rng.random() < .3 else [])))
            n -= 1
    sig = rng.choice(["void f(void)", "int f(int a)", "void f(s32 a, s32 b)", "void g(void)"])
    mac = rng.choice(["", "", "#define f(x) x\n"]) if rng.random() < .1 else ""
    return pre + sig + "\n{\n    " + "\n    ".join(lines) + "\n}\n" + mac


def read(rng):
    return [source(rng), rng.choice(["f"] * 8 + ["g", "h"])]


def w_read(source, name):
    from decomprepair.repair_source_view import read as r
    v = r(source, name)
    return None if v is None else (v.opening, v.end, v.clean)


WRAPPERS = {"repair_source_view.read": w_read}
FUNCTIONS = {"repair_source_view.read": read}
