"""Generators for dead_operand_accumulate (tests/module_diff.py): `x->f = ALIGN(base + size + 0xF)` statements over local sums."""
from . import common

NAMES = ["func_80001000", "alloc", "f"]


def stmt(rng):
    left = rng.choice(["base", "n", "p"])
    right = rng.choice(["size", "0x10", "8u", "base", "k"])
    tail = rng.choice(["+ 0xF)", "+ 0xF) & ~0xF)", ")", "- 1)", "+ k)"])
    lhs = rng.choice(["slot->second", "x", "a == b", "y[1] ", "*p", "z <= "])
    opn = rng.choice(["", "", "(", "f", "x*"])
    pre = rng.choice(["    ", "  ", "\t", " x = 1; "])
    expr = f"{opn}({left} + {right} {tail}" if opn != "f" else f"f({left} + {right} {tail}"
    return f"{pre}{lhs} = {expr};"


def variants(rng):
    name = rng.choice(NAMES)
    decls = [f"    {rng.choice(['s32', 'u32', 'int', 'unsigned short', 'char'])} {n};" for n in rng.sample(["base", "n", "k", "size"], rng.randint(0, 4))]
    if rng.random() < .1:
        decls.append("    int *p; s32 *base2;")
    body = [stmt(rng) for _ in range(rng.randint(1, 4))]
    if rng.random() < .3:
        body.append(rng.choice(["    base = 2;", "    y = base;", "    z = &base;", "    for (;;) {}", "    return base;", "    goto x;", "    while (1) ;"]))
    if rng.random() < .15:
        body.insert(0, "    " + rng.choice(["s32 q = base;", "volatile int v;", "do { } while (0);"]))
    src = "s32 %s(s32 a) {\n%s\n%s\n}\n" % (name, "\n".join(decls), "\n".join(body))
    if rng.random() < .05:
        src = common.c_text(rng, 6)
    return [src, name]


FUNCTIONS = {"dead_operand_accumulate.variants": variants}
