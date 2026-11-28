"""Generators for constant_chain_swap (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001234", "fill", "bar"]

LVALUES = [
    "a", "b", "x", "*p", "a[i]", "b->c[i]", "(*p).x", "M2C_FIELD(p, s32 *, 4)",
    "sizeof(s32)", "a /* c */", "b[k + 1]", "a = a", "*p++", "a[--i]", "(a[0]",
    "foo(x)", "return a", "else b", "while a", "if (x)", "p += 1",
]
VALUES = ["0", "1", "-1", "0xFFFF", "0X1A2B", "100u", "42UL", "3.5f", "2.0", "y"]


def source(rng, name):
    lines = []
    if rng.random() < 0.2:
        lines.append("    volatile s32 v;")
    count = rng.randint(1, 10)
    for _ in range(count):
        lhs = rng.choice(LVALUES)
        rhs = rng.choice(LVALUES)
        val = rng.choice(VALUES)
        if rng.random() < 0.15:
            lines.append(f"    {lhs} = {lhs} = {val};")
        else:
            lines.append(f"    {lhs} = {rhs} = {val};")
    if rng.random() < 0.1:
        lines.append("    #pragma test")
    if rng.random() < 0.15:
        lines.append(f"    {common.c_text(rng, 4)}")
    body = "\n".join(lines)
    if rng.random() < 0.25:
        return f"void {name}(void) {{ {rng.choice(['a', '*p'])} = {rng.choice(['b', 'q->x'])} = 1;\n{body}\n}}\n"
    return f"void {name}(void) {{\n{body}\n}}\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"constant_chain_swap.variants": args}
