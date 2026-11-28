"""Generators for round_up_steps (tests/module_diff.py): round-up statements of a variable, varied in casts, scale and type."""
from . import common


def statement(rng):
    x = rng.choice(["size", "n", "len"])
    k = rng.choice(["0xF", "15", "0x1F", "0Xf", "017", "3"])
    nv = rng.choice([4, 4, 4, 5, 2])
    n = rng.choice([str(nv), str(nv), hex(nv)])
    if rng.random() < .03:
        n = "04"
    op = rng.choice(["<<", "<<", "*"])
    back = rng.choice([None] * 6 + ["0x10", "16", "32", "0x20", "4"])
    if rng.random() < .02:
        back = "07"
    if back is None:
        back = n if op == "<<" else rng.choice([str(1 << nv), hex(1 << nv)])
    cast = rng.choice(["(u32) ", "(u32)", "", "(u32) "])
    inner = rng.choice([f"{cast}({x} + {k})", f"({cast}{x} + {k})", f"(({x}) + {k})", f"{cast}({cast}{x} + {k})", f"(({cast}{x}) + {k})", f"({x} + {k})"])
    outer = rng.choice(["", "", "(u32) "])
    rhs = rng.choice([f"{outer}({inner} >> {n}) {op} {back}", f"{outer}({outer}{inner} >> {n}) {op} {back}", f"({inner} >> {n}) {op} {back}"])
    if rng.random() < .1:
        rhs = rhs.replace(x, rng.choice(["other", "size"]), 1)
    pre = rng.choice(["    ", "    ", "\t", "  ", "    if (1) ", "    a = 1; "])
    return f"{pre}{x} = {rhs};"


def variants(rng):
    params = rng.choice(["u32 size, s32 n, u32 len", "s32 size, u32 n, s32 len", "u32 size, u32 n, u32 len", "s32 size, s32 n, s32 len"])
    stmts = [statement(rng) for _ in range(rng.randint(0, 4))]
    if rng.random() < .15:
        stmts.append(common.c_text(rng, 5))
    body = "\n".join(stmts)
    other = statement(rng)
    return [f"void f({params}) {{\n{body}\n    send(size, n);\n}}\nvoid g(u32 size, s32 n, u32 len) {{\n{other}\n}}\n", rng.choice(["f"] * 9 + ["g", "missing"])]


FUNCTIONS = {"round_up_steps.variants": variants}
