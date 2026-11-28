"""Generators for condition_value_local (tests/module_diff.py): `if (E OP K) { x = K2; } else { x = E; }` shapes."""


def args(rng):
    e = rng.choice(["rows[i].alpha + 8", "p->x + 1", "(p->x + 1)", "*q + 2", "p->x", "rows[i].a", "x + y", "g(p->x) + 1", "p->x++", "(*(s32 *) p) - 4", "a.b.c + 1", "-p->x"])
    op = rng.choice([">=", ">", "<", "<=", "==", "!=", ">=", ">="])
    lit = rng.choice(["0xFF", "0xFFU", "10", "-1", "0", "0x10UL", "k", "1 + 2"])
    cond = f"{e} {op} {lit}"
    if rng.random() < .1:
        cond = f"({cond})"
    if rng.random() < .1:
        cond += rng.choice([" && x", " || y", " ? 1 : 0"])
    store = rng.choice([e, e, e.strip("()"), "p->x + 2", "0"])
    lhs = rng.choice(["rows[i].alpha", "p->x", "z", "*q", "x == 1", "q++"])
    first = f"{lhs} = {store};"
    other = rng.choice([f"{lhs} = 0xFF;", "y = 1;", f"{lhs} = {e};"])
    if rng.random() < .5:
        arms = f"{{\n    {first}\n  }} else {{\n    {other}\n  }}"
    elif rng.random() < .6:
        arms = f"{{\n    {other}\n  }} else {{\n    {first}\n  }}"
    elif rng.random() < .5:
        arms = f"{{\n    {first}\n  }}"
    else:
        arms = f"{{\n    {first}\n  }} else if (x) {{ y = 2; }}"
    pre = rng.choice(["", "", "  int compared;\n", "  int compared_;\n", "#define X 1\n"])
    src = f"void f(u16 i)\n{{\n{pre}  if ({cond}) {arms}\n  if (x) {{ z = 1; }}\n}}\n"
    return [src, rng.choice(["f"] * 14 + ["zz"])]


FUNCTIONS = {"condition_value_local.variants": args}
