"""Generators for sibling_arm_scope (tests/module_diff.py): a dispatch whose arms each set the same pointer `p = &T[0];`,
sometimes guarded by a global that the first arm reads again."""
from .wave3_m_common import func


def cmp(rng, p):
    return rng.choice([f"{p}[0] != n", f"{p}[1] != n - 1", f"{p}[0] == 2", f"{p}[1] != m", f"*{p} == 1"])


def arm(rng, p, sym, g):
    lines = [rng.choice([f"{p} = &{sym}[0];", f"{p} = {sym};", f"{p} = &{sym};", f"{p}  =  &{sym} [ 0 ] ;", f"{p} = &{sym}[1];"])]
    chain = f"if ({cmp(rng, p)}) {{ f = 1; }}"
    for _ in range(rng.randint(0, 2)):
        chain += f" else if ({cmp(rng, p)}) {{ f = {rng.randint(1, 3)}; }}"
    lines.append(chain)
    if g and rng.random() < .6:
        lines.append(f"if ({g} > 3) {{ h = {g}; }}")
    return " ".join(lines)


def body(rng, p, sym, g):
    arms = [f"if (mode == 0) {{ {arm(rng, p, sym, g)} }}"]
    for k in range(1, rng.randint(2, 3)):
        arms.append(f"else if (mode == {k}) {{ {arm(rng, p, sym, g)} }}")
    text = "\n    ".join(arms)
    if g and rng.random() < .7:
        inner = rng.choice([f"if ({g} == 1) {{ f = {g}; x = 2; }}", f"if (y > 1) {{ f = {g} + 1; }}", f"if (y) {{ {g} = 1; }}", f"if (y) {{ f = foo({g}); }}",
                            f"if (y) {{ {g}++; }}", f"if (y) {{ q = &{g}; }}"])
        text = f"if ({g} {rng.choice(['<', '!=', '==', '>='])} {rng.choice(['3', '-1', 'K'])}) {{\n    {inner}\n    {text}\n    }}"
        if rng.random() < .8:
            text = text.replace("{\n    if (", "{\n    if (", 1)
    if rng.random() < .08:
        text += rng.choice(["\n    return;", "\n    break;", "\n    lab: f = 1;"])
    return "    " + text


def variants(rng):
    sym = rng.choice(["T", "tbl"])
    g = rng.choice(["G", "gMode", ""])
    p = rng.choice(["p", "ptr"])
    decls = rng.choice([f"    u8 *{p};", f"    u8 *{p}, *q;", f"    u8 * {p} ;", f"    u8 {p};", f"    register u8 *{p};"]) + "\n    s32 f, n, m, mode, y, x, h;\n"
    pre = f"extern u8 {sym}[4];\n" + (f"extern s32 {g};\n" if g and rng.random() < .93 else "")
    src = func(rng, decls + body(rng, p, sym, g), pre=pre)
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [src, name]


FUNCTIONS = {"sibling_arm_scope.variants": variants}
