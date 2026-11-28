"""Generators for cursor_offset_rebase (tests/module_diff.py): a cursor started K bytes into a record and stepped beside the base."""
from . import common

BASES = ["p", "base", "rec"]
CURS = ["q", "cur", "r"]
TYPES = ["char", "u8", "s8", "u16", "s16", "u32", "s32", "s32", "int"]


def read(rng, q, start):
    r = rng.random()
    if r < .4:
        off = rng.choice([-start, -start, 0, 2, 4, 6, -2, -4, rng.randint(-8, 8)])
        return f"(((char *) {q}) + ({off}))" if off < 0 and rng.random() < .9 else f"(((char *) {q}) + {abs(off)})"
    n = rng.choice([start // 2, start // 4, 1, 2, 3, start]) or 1
    return f"(((%s *) {q}) - {n})" % rng.choice(["u8", "s8", "u16", "s16", "u32", "s32"])


def source(rng):
    p, q = rng.sample(BASES, 1)[0], rng.choice(CURS)
    ind = rng.choice(["    ", "\t"])
    start = rng.choice([2, 4, 4, 6, 8, 12, rng.randint(1, 20)])
    ptype = rng.choice(TYPES)
    out = ["void f(void) {", f"{ind}{ptype} *{p};", f"{ind}char *{q};"]
    if rng.random() < .85:
        out.append(f"{ind}{p} = {rng.choice(['0', 'arg0', '(%s *) arg0' % ptype])};")
    if rng.random() < .1:
        out.append(f"{ind}{p} = (u8 *) arg1;")
    if rng.random() < .5:
        out.append(f"{ind}{q} = ((char *) {p}) + {start};")
    else:
        out.append(f"{ind}{q} = {p} + {start};")
    out.append(f"{ind}while (i < 4) {{")
    for _ in range(rng.randint(0, 5)):
        out.append(f"{ind}{ind}x = {read(rng, q, start)};")
    if rng.random() < .2:
        out.append(f"{ind}{ind}{p} += 2;")
    if rng.random() < .15:
        out.append(f"{ind}{ind}{common.c_text(rng, 3)}")
    if rng.random() < .95:
        out.append(f"{ind}{ind}{q} += {rng.choice([2, 4, 6, 6, 8, 12])};")
    out.append(f"{ind}}}")
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"cursor_offset_rebase.variants": variants}
