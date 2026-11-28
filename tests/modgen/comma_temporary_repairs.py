"""Generators for comma_temporary_repairs (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "lookup", "f"]
VALUES = ["i * 0x18", "i + 1", "a - b", "*p", "q->x * 4", "f(i)", "i++", "x = 1", "(i << 2)", "arr[i]", "'\\n'", "i * 0x18"]


def function(rng, name):
    v = rng.choice(["temp_v1", "temp_a0", "t"])
    val = rng.choice(VALUES)
    decl = rng.choice([f"s32 {v};", f"s32 {v};", f"u8 *{v};", f"int  {v} ;", ""])
    first = rng.choice([
        f"if ((i >= 0x10U) || ({v} = {val}, (*(&D_80107B68 + {v}) == 0))) {{",
        f"if (({v} = {val}, ({v} > 3)) && c) {{",
        f"if (g() || ({v} == 2) || ({v} = {val}, 1)) {{",
        f"if (a && ({v}={val}  ,  ({v} != 0))) {{",
    ])
    mid = rng.choice(["    return g(0x3004);", "    x = 1;", f"    {v} = 3;", f"    i = {v};", "    i++;"])
    last = rng.choice([f"return {v} + &D_80107B6A;", f"y = {v};", f"return {v};", "return 0;", f"{v} += 1;"])
    lines = [f"  {decl}" if decl else "", f"  {first}", mid, "  }", f"  {last}"]
    if rng.random() < .1:
        lines.insert(1, common.c_text(rng, 4))
    return "int %s(int i) {\n%s\n}\n" % (name, "\n".join(l for l in lines if l))


def variants(rng):
    name = rng.choice(NAMES)
    parts = [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 2))]
    if not any(f" {name}(" in p for p in parts):
        parts.append(function(rng, name))
    rng.shuffle(parts)
    return ["\n".join(parts), name]


FUNCTIONS = {"comma_temporary_repairs.variants": variants}
