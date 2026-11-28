"""Generators for debug_assembler_layout (tests/module_diff.py): an if/else with a one-statement then arm and an operand-line product, under -g flags."""
from . import common


def operand(rng):
    t = rng.choice(["s32", "u32", "f32", "unsigned int", "s16", "AddrWord"])
    e = rng.choice(["a >> 10", "b + c", "x", "(a + b)", "a - 1", "f(a) + 1"])
    op = rng.choice(["*", "*", "/", "%", "+"])
    return f"    {t} d{rng.randint(0, 2)} = ({e}) {op} {rng.choice(['v', '3', 'a + 1'])};\n"


def branch(rng):
    pre = rng.choice(["    t = a + 1;\n", "    t = b;\n", "    t = f(a);\n", "    t = a;\n    ", "", "    x = 1;\n    t = a * 2;\n", "    t = t + 1;\n"])
    cond = rng.choice(["a", "a > b", "t"])
    then = rng.choice(["        p = q;\n", "        p = q; r = 1;\n", "        p = 1;", "        return;\n", "        p = t;\n"])
    gap = rng.choice(["\n", "\n\n", " ", ""])
    els = rng.choice(["        r = 2;\n", "        r = t;\n", "        goto L;\n"])
    sep = rng.choice(["    } else {\n", "    }\n    else {\n", "    } else {"])
    if rng.random() < .1:
        return f"{pre}    if ({cond}) {{\n{then}{gap}{sep}{els}    }}\n"
    return f"{pre}    if ({cond}) {{\n{then}{gap}{sep}{els}    }}\n"


def args(rng):
    name = rng.choice(["func_80001000", "f"])
    decls = "    s32 t, x, p, q, r;\n"
    body = "".join(rng.choice([operand, branch, branch])(rng) for _ in range(rng.randint(1, 3)))
    if rng.random() < .05:
        body += "    d = __LINE__;\n"
    src = f"void {name}(s32 a, s32 b, s32 c) {{\n{decls}{body}}}\n"
    flags = rng.choice([["-O2", "-g"], ["-g3"], ["-g0"], [], ["-ggdb", "-g0"], ["-g0", "-g2"], ["-O2"], ["-ggdb2"]])
    header = rng.choice([""] * 9 + ["#line 3\n"])
    return [src, name if rng.random() < .95 else "other", flags, header, rng.choice(["mips", "mips", "", "arm"])]


FUNCTIONS = {"debug_assembler_layout.variants": args}
