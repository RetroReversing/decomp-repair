"""Generators for zero_chain_repairs (tests/module_diff.py): functions with `a = (b = 0);` chains over s32/u32 locals, macros and typedefs."""
from decomprepair import zero_chain_repairs

from . import common

VARS = ["a", "b", "c", "d", "count", "idx"]


def chain(rng, vs):
    a, b = rng.choice(vs), rng.choice(vs)
    return "    " + rng.choice([f"{a} = ({b} = 0);", f"{a} = {b} = 0;", f"{a} = ( {b} = 0 );", f"{a}={b}=0;", f"{a} = ({b} = 1);",
                              f"{a} = ({b} = 0); /* c */", f"f({a} = ({b} = 0));", f"{a} = ({b} = 0) + 1;"])


def body(rng):
    kinds = [rng.choice(["int", "int", "int", "unsigned int", "s32", "u32", "u8"]) for _ in VARS]
    decls = []
    for v, k in zip(VARS, kinds):
        if rng.random() < .8:
            decls.append(f"    {k} {v};")
    if rng.random() < .3 and len(VARS) > 3:
        decls.append(f"    {rng.choice(['s32', 'int'])} {', '.join(rng.sample(VARS, 2))};")
    if rng.random() < .1:
        decls.append(f"    s32 *{rng.choice(VARS)};")
    vs = [d.split()[-1].rstrip(";") for d in decls] or VARS
    lines = decls[:]
    for _ in range(rng.randint(0, 6)):
        k = rng.random()
        if k < .6:
            lines.append(chain(rng, VARS if rng.random() < .3 else vs))
        elif k < .7:
            lines.append("    if (x) {\n" + chain(rng, vs) + "\n    }")
        elif k < .8:
            lines.append(f"    for (a = (b = 0); a < 3; a++) {{ }}")
        elif k < .85:
            lines.append(f"    p = &{rng.choice(VARS)};")
        else:
            lines.append("    " + common.c_text(rng, 4))
    return "\n".join(lines)


def source(rng, name):
    return f"s32 {name}(void) {{\n{body(rng)}\n    return 0;\n}}\n"


def args(rng):
    name = rng.choice(["func_80001000", "foo"])
    header = ""
    if rng.random() < .3:
        header = rng.choice(["typedef signed int s32;\ntypedef unsigned int u32;\n", "typedef int s32;\n", "typedef signed int s32;\n", "typedef int s32;\ntypedef unsigned int u32;", "typedef long s32;", "#define a 0\n",
                             "#define X(v) v\n", "#define Z (a)\n", "#define s32 int\n", "#include <x.h>\n", "typedef unsigned long u32;\n#define W(q) (q = 0)\n",
                             "#define V 1\n#define U(x) f(b)\n"])
    src = source(rng, name if rng.random() < .95 else "other")
    if rng.random() < .05:
        src = src.replace("return 0;", "asm(\"nop\");")
    language = rng.choice(["c"] * 19 + ["cpp"])
    bits = rng.choice([32] * 19 + [16])
    return [src, name, header, language, bits]


FUNCTIONS = {"zero_chain_repairs.variants": args}
WRAPPERS = {"zero_chain_repairs.variants": lambda s, n, h, language, bits: zero_chain_repairs.variants(s, n, h, language=language, int_bits=bits)}
