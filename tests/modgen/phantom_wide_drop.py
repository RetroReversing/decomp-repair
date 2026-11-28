"""Generators for phantom_wide_drop (tests/module_diff.py): functions holding phantom_wide blocks."""
from . import common

BLOCKS = ["{ long long phantom_wide = x; }", "{ unsigned long long phantom_wide2 = 0; }", "{ s64 phantom_a = f(1); }",
          "{\n        u64 phantom_wide = y;\n    }", "{ signed long   long phantom_q = z; }", "{ long long other = x; }",
          "{ long long phantom_wide; }", "{ int phantom_wide = 1; }", "{ long long phantom_wide = x; y = 2; }"]


def variants(rng):
    lines = []
    for _ in range(rng.randint(0, 5)):
        r = rng.random()
        if r < .45:
            b = rng.choice(BLOCKS)
            lines.append(rng.choice(["    ", "", "\t", "    x = 1; ", "    ", "  "]) + b + rng.choice(["", "", " ", " y = 2;", " /* c */", " // c"]))
        elif r < .55:
            lines.append("    /* " + rng.choice(BLOCKS) + " */")
        else:
            lines.append("    " + common.c_text(rng, 4).replace("\n", " "))
    src = "void func_80001000(void) {\n" + "\n".join(lines) + rng.choice(["\n}\n", "\n}", "\n}\n\n"])
    if rng.random() < .25:
        src = "static int g;\n" + src + "void func_80003000(void) {\n    " + rng.choice(BLOCKS) + "\n}\n"
    return [src, rng.choice(["func_80001000"] * 8 + ["func_80003000", "zz"])]


FUNCTIONS = {"phantom_wide_drop.variants": variants}
