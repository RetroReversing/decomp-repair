"""Generators for narrow_value_shadows (tests/module_diff.py): locals of mixed widths, casts, arms of `if`, `for` counters."""
from . import common

WIDE = ["s32", "u32", "int", "unsigned int", "long", "s32", "u32"]
NARROW = ["u16", "s16", "u8", "s8"]
NAMES = ["ty", "tx", "x", "n", "i", "j", "k", "v"]


def decls(rng):
    out = []
    names = rng.sample(NAMES, rng.randint(3, 6))
    i = 0
    while i < len(names):
        k = rng.randint(1, 3)
        group = names[i:i + k]
        i += k
        t = rng.choice(WIDE + NARROW + NARROW)
        sep = rng.choice([", ", ", ", ","])
        out.append(f"  {t} {sep.join(group)};")
    return out, names


def stmt(rng, names, depth=0):
    a, b = rng.choice(names), rng.choice(names)
    r = rng.random()
    if r < .15:
        return f"{a} = {rng.choice(['f()', '3', f'{b} + 1', f'{b} * 4 + {a}', f'{a} + {b} * i', 'g(a)', f'{b} << 2', f'{a} ? 1 : 2'])};"
    if r < .3:
        return f"y = (({rng.choice(NARROW)}) {a}) * 2 + (({rng.choice(NARROW)}) {a} + {b});"
    if r < .4:
        return f"z = {a} * {b} + {a};"
    if r < .5:
        return f"{rng.choice(['foo', 'bar'])}({a}, {b});"
    if r < .55:
        return f"{a}++;" if rng.random() < .5 else f"{a} += 2;"
    if r < .6:
        return f"t[{a}] = ({rng.choice(NARROW)}) {b};"
    if r < .64:
        return f"p = &{a};"
    if r < .7 and depth < 2:
        return f"for ({a} = 0; {a} {rng.choice(['<', '<', '<='])} {rng.choice(['n', '(u16) m', 'm + 1', '(s16)q'])}; {rng.choice([f'{a}++', f'++{a}', f'{a} += 1', f'{a} += 2'])}) {{ {stmt(rng, names, depth + 1)} {stmt(rng, names, depth + 1)} }}"
    if r < .9 and depth < 3:
        body = " ".join(stmt(rng, names, depth + 1) for _ in range(rng.randint(1, 4)))
        s = f"if ({rng.choice([f'{a} != 9', 'c', f'{a} < {b}'])}) {{ {body} }}"
        if rng.random() < .5:
            s += f" else {{ {' '.join(stmt(rng, names, depth + 1) for _ in range(rng.randint(1, 3)))} }}"
        return s
    return f"{a} = {b};"


def source(rng):
    d, names = decls(rng)
    out = ["void f(s32 a) {"] + d
    for _ in range(rng.randint(2, 7)):
        out.append("  " + stmt(rng, names))
        if rng.random() < .1:
            out.append("  " + common.c_text(rng, 4))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"narrow_value_shadows.variants": variants}
