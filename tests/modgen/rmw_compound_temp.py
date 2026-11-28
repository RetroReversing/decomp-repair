"""Generators for rmw_compound_temp (tests/module_diff.py): flag-word read-modify-writes."""
from . import common
from .wave3_m_common import func

LVS = ["p->state", "*(u16 *)((char *)p + 4)", "F(p, u8, 2)", "M2C_FIELD(p, s16 *, 0x10)", "*(s32 *)q", "p->f", "g(p)->x",
       "*(u32 *)(p++)", "*(u8 *)&flags"]


def stmt(rng, n):
    lv = rng.choice(LVS)
    mask = rng.choice(["~0xFC", "0xFF00", "~(0x10)", "(~0x3)", "m", "0x7F"])
    k = rng.choice(["0x10", "2", "k", "0x8000U", "1 << 3"])
    form = rng.random()
    if form < .35:
        return f"    {lv} = ({lv} & {mask}) | {k};"
    if form < .55:
        return f"    {lv} |= {k};"
    if form < .8:
        t = rng.choice(["w", "t", "tmp"])
        return f"    {t} = {lv};\n    {t} = ({t} & {mask}) | {k};\n    {lv} = {t};"
    if form < .85:
        return f"    {lv} = ({lv} & {mask}) | {k}; foo();"
    return rng.choice(["    call();", "    if (c) { x = 1; }", common.c_text(rng, 3) + ";"])


def variants(rng):
    body = [stmt(rng, i) for i in range(rng.randint(1, 4))]
    if rng.random() < .05:
        body.append("    rmw1 = 0;")
    if rng.random() < .3:
        body.insert(0, "    if (c) {\n" + stmt(rng, 9) + "\n    }")
    head = ["    u32 w;", "    u32 t;"] if rng.random() < .6 else []
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(head + body)), name]


FUNCTIONS = {"rmw_compound_temp.variants": variants}
