"""Generators for repeated_element_pointer (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    arr = rng.choice(["T", "tab", "Entries"])
    typ = rng.choice(["Entry", "struct Entry", "const struct Entry", "unsigned  char", "Entry *", "s32"])
    decl = f"extern {typ} {arr}[{rng.choice(['10', '', 'N', ''])}];"
    index = rng.choice(["i", "S[i].idx", "0", "2", "n + 1", "o->k", "i++", "f(i)", "a.b", "*p", "x][y"])
    idx_text = f"{arr}[{index}]"
    members = ["x", "y", "z", "w"]
    lines = []
    for k in range(rng.randint(1, 5)):
        tgt = rng.choice(["dx", "dy", "dz", "i", "n", "o->v", "s.f"])
        op = rng.choice(["=", "=", "=", "+=", "-=", "<<=", "=="])
        if rng.random() < .1:
            rhs = f"f({idx_text}.{rng.choice(members)})"
        elif rng.random() < .1:
            rhs = f"{idx_text}.{rng.choice(members)}++"
        else:
            rhs = f"{idx_text}.{rng.choice(members)} - {rng.choice(['o->x', '1', 'c'])}"
        if rng.random() < .1:
            rhs = f"{arr}[{index}] + 1"
        lines.append(f"    {tgt} {op} {rhs};")
    if rng.random() < .3:
        lines.insert(rng.randint(0, len(lines)), "    " + rng.choice(["u = 1;", "{", "}", "return;", "x = y;"]))
    body = ["    s32 i;", "    s32 n;", "    s32 dx;", "    s32 dy;", "    s32 dz;"] if rng.random() < .8 else []
    body += lines
    if rng.random() < .07:
        body.append(rng.choice(["    volatile int q;", "    goto out;", "    int element;"]))
    if rng.random() < .05:
        body.append(common.c_text(rng, 4))
    src = func(rng, "\n".join(body))
    header = ""
    if rng.random() < .6:
        header = decl
    else:
        src = decl + "\n" + src
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [src, name, header]


FUNCTIONS = {"repeated_element_pointer.variants": variants}
