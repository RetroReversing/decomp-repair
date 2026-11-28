"""Generators for condition_value_reuse (tests/module_diff.py): `if (A && B)` guards next to dead integer locals and loops."""
from . import common


def cases(rng):
    v = rng.sample(["v0", "v1", "tmp", "cnt"], rng.randint(1, 3))
    decls = [f"    {rng.choice(['s32', 'u16', 'int', 'unsigned int', 'register u8', 'f32', 'short'])} {n};" for n in v]
    a = rng.choice(["a & 1", "(a & 1)", "a", "x == y", "p[0] != 0", "a >= 3", "a & 1", "a", "f(a)", "a++"])
    b = rng.choice(["b & 2", "(b & 2)", "b", "(b)", "b > c", "g(b)", "(b & 2) != 0", "b & 2", "b", "b > c", "b = 3"])
    cond = rng.choice([f"{a} && {b}", f"({a}) && ({b})", f"{a} && {b} && c", f"{a}", f"{a} || {b}", f"[{a}] && {b}"] + [f"{a} && {b}"] * 6)
    pre = []
    for n in v:
        if rng.random() < .5:
            pre.append(f"    {n} = (u16) h();")
        if rng.random() < .3:
            pre.append(f"    z = {n} & 0xFF;")
    inside = rng.choice(["    y = 1;", "    y = 1;", "    y = 1;", f"    {rng.choice(v)} = 2;", f"    z = {rng.choice(v)};"])
    guard = f"    if ({cond}) {{\n{inside}\n    }}"
    wrap = rng.choice(["{g}", "{g}", "    while (k) {{\n{g}\n    }}", "    for (i = 0; i < 3; i++) {{\n{g}\n    }}", "    do {{\n{g}\n    }} while (k);", "    while k {{\n{g}\n    }}"]).replace("{{", "{").replace("}}", "}")
    wrapped = wrap.replace("{g}", guard)
    post = rng.choice(["", f"    {rng.choice(v)} = 7;", "", "", f"    z = {rng.choice(v)};", f"    {rng.choice(v)} == 1;", f"    {rng.choice(v)}++;"])
    src = "void f(s32 a, s32 b)\n{\n" + "\n".join(decls + pre) + "\n" + wrapped + "\n" + post + "\n}\n"
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    if rng.random() < .05:
        src = src.replace("    if (", "#if 1\n    if (", 1)
    args = [src, rng.choice(["f"] * 19 + ["zz"])]
    if rng.random() < .1:
        args.append(rng.choice(["arm", "mips"]))
    return args


FUNCTIONS = {"condition_value_reuse.variants": cases}
