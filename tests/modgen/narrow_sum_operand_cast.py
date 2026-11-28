"""Generators for narrow_sum_operand_cast (tests/module_diff.py): narrow stores with a parenthesised literal sum on the right."""
from . import common

NARROW = ["u16", "s16", "u8", "s8", "unsigned char", "short", "signed short", "u32", "int"]
SUMS = ["x + 0xFFC7U", "x - 4", "a + b + 1", "(x) + 3", "x * 2 + 1", "x + y", "(u16) (x + 3)", "(u8)(y + 0x10)", "g[2] + 0x20", "x - 0x7fL", "(a + 1) - 2", "x<<2 + 5", "f(x) + 1"]


def stmt(rng, arrays):
    t = rng.choice(NARROW)
    r = rng.random()
    if r < .5:
        lhs = f"*({t} *)(q + 0x{rng.randint(0, 64):x})"
        if rng.random() < .2:
            lhs = "(" + lhs
    elif r < .8 and arrays:
        lhs = f"{rng.choice(arrays)}[{rng.choice(['i', '3', 'i + 1'])}]"
    else:
        lhs = rng.choice(["x", "*p", "q->f", "arr[2]", "u[1]"])
    parts = [rng.choice(["W", "w1", "a"]), f"({rng.choice(SUMS)})"]
    if rng.random() < .3:
        parts.append(f"({rng.choice(SUMS)})")
    rng.shuffle(parts)
    ops = [rng.choice(["+", "-", "+", "*", "|"]) for _ in parts]
    rhs = parts[0]
    for o, p in zip(ops, parts[1:]):
        rhs += f" {o} {p}"
    if rng.random() < .15:
        rhs = f"({rhs})"
    if rng.random() < .1:
        rhs = f"{rng.choice(['(u8)', '(int)', 'foo'])}{rhs}" if rng.random() < .5 else f"({rng.choice(SUMS)})"
    return f"{lhs} = {rhs};"


def source(rng):
    arrays = rng.sample(["tab", "buf", "arr", "u"], rng.randint(0, 2))
    out = []
    for n in arrays:
        out.append(f"{rng.choice(['', 'extern ', 'static '])}{rng.choice(NARROW)} {n}[{rng.randint(1, 8)}];")
    out.append("void f(s32 a) {")
    for _ in range(rng.randint(1, 5)):
        out.append("    " + (stmt(rng, arrays) if rng.random() < .9 else common.c_text(rng, 4)))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"narrow_sum_operand_cast.variants": variants}
