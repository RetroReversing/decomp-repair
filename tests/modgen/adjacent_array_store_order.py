"""Generators for adjacent_array_store_order (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def num(rng):
    return rng.choice(["0", "1", "2", "3", "0x1", "0x2", "4", "1", "2", "0", "010", "3u", "0X10"] if rng.random() < .1 else ["0", "1", "2", "3", "4", "0x1", "0x2"])


def value(rng):
    return rng.choice(["x", "0", "a + 1", "y * 2", "f(3)", "M2C_FIELD(p, s32 *, 4)", "sizeof(int)", "arr[0]", "-1", "&D[i - 1]", "&D[i]", "*p", "q->r", "D"])


def array_part(rng):
    ind = rng.choice(["    ", "    ", "\t"])
    lines = []
    for ind2 in (ind, ind if rng.random() < .93 else ind + " "):
        lines.append(f"{ind2}{rng.choice(['a', 'a', 'a', 'b'])}[{rng.choice([' ', ''])}{num(rng)}{rng.choice([' ', ''])}]{rng.choice([' ', ''])}={rng.choice([' ', ''])}{value(rng)};{rng.choice(['', ' '])}")
    return "\n".join(lines)


def element_part(rng):
    arr = rng.choice(["D", "D", "E"])
    f1, f2 = rng.choice([("prev", "next"), ("next", "next"), ("a", "b")])
    v = lambda: rng.choice(["&D[i - 1]", "&D[i]", "0", "x", "a + 1", "*p", "f(2)", "q * 2", "&D[i].next", "&D", "-1", "(x + 2) * 3", "x * 4"])
    sep = rng.choice([" ", "\n    ", "", "\n\n    "])
    return f"    {arr}[i] .{f1} = {v()};{sep}{rng.choice(['D', 'D', 'E'])}[ i - 1 ].{f2}={v()};"


def variants(rng):
    decl = rng.choice(["s32 a[4];", "u8 a[8];", "f32 b[2];", "int a[ 4 ];", "s32 b[4]; s16 a[3];", "long a[4];", ""])
    parts = [decl]
    k = rng.random()
    if k < .5:
        parts.append(array_part(rng))
    elif k < .9:
        parts.append(element_part(rng))
    else:
        parts.append(array_part(rng))
        parts.append(element_part(rng))
    if rng.random() < .1:
        parts.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .96 else "missing"
    return [func(rng, "\n".join(parts)), name]


FUNCTIONS = {"adjacent_array_store_order.variants": variants}
