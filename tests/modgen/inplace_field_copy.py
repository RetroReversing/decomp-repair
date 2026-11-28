"""Generators for inplace_field_copy (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    ind = rng.choice(["    ", "    ", "\t"])
    w = rng.choice(["w", "word", "v"])
    names = ["r", "k", "x", "y", "z"]
    rng.shuffle(names)
    tys = rng.choice(["s32", "u32", "unsigned  int", "u16", "int", "float"])
    body = []
    if rng.random() < .95:
        body.append(f"    {tys} {w};")
    for n in names[:3]:
        if rng.random() < .9:
            body.append(f"    s32 {n};")
    if rng.random() < .05:
        body.append(f"    s32 {w};")
    rhs = [f"({w} >> 5) & 0x1F", f"{w} & 0x1F", f"({w} >> 10) & 0x1F", f"{w} * 2", f"({w} << 1) & 0xFFE", "a + 1", f"(u16) {w}", f"f({w})", f"{w}++",
           f"{w} - 1", f"(s32) ({w})", "sizeof(int)"]
    lines = [f"{ind}{names[0]} = {w} & 0x1F;", f"{ind}{names[1]} = ({w} >> 5) & 0x1F;"]
    for _ in range(rng.randint(0, 2)):
        lines.append(f"{ind}{rng.choice(names)} = {rng.choice(rhs)};")
    lines.append(f"{ind}{w} = {rng.choice(rhs[:3] + rhs[3:5])};")
    if rng.random() < .3:
        lines.insert(rng.randint(0, len(lines)), f"{ind}{rng.choice(names)} = {rng.choice(rhs)};")
    if rng.random() < .1:
        lines.insert(rng.randint(0, len(lines)), rng.choice(["", f"{ind}if (c) {{", "  q = 1;", f"{ind}{w} += 1;"]))
    body += lines
    if rng.random() < .15:
        body.append(f"    p = &{w};")
    if rng.random() < .1:
        body.append("    volatile int q;")
    if rng.random() < .05:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"inplace_field_copy.variants": variants}
