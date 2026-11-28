"""Generators for deref_postinc_split (tests/module_diff.py)."""
from . import common

NAMES = ["walk", "func_80002000", "unpack"]


def source(rng, name):
    dests = ["a", "b", "c", "val", "p"]
    vars_ = ["p", "in", "q", "ptr"]
    ops = ["++", "--"]
    lines = []
    guard_kw = rng.choice(["", "", "", "volatile s32 v;", "asm(\"nop\");", "__asm__(\"nop\");"])
    if guard_kw:
        lines.append(f"    {guard_kw}")
    for _ in range(rng.randint(0, 10)):
        d = rng.choice(dests)
        v = rng.choice(vars_)
        op = rng.choice(ops)
        indent = rng.choice(["    ", "\t", "        "])
        shape = rng.choice([
            f"{indent}{d} = *{v}{op};",
            f"{indent}{d} = * {v} {op};",
            f"{indent}x = 1; {d} = *{v}{op};",
            f"{indent}if (a) {d} = *{v}{op};",
            f"{indent}lbl: {d} = *{v}{op};",
        ])
        lines.append(shape)
    if rng.random() < 0.15:
        lines.append(f"    {common.c_text(rng, 4)}")
    body = "\n".join(lines)
    if rng.random() < 0.2:
        return f"void {name}(u8 *p) {{ a = *p++;\n{body}\n}}\n"
    return f"void {name}(u8 *p, u8 *in) {{\n{body}\n}}\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"deref_postinc_split.variants": args}
