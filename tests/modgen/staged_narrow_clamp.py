"""Generators for staged_narrow_clamp (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func

LOADS = ["*(u8 *) p", "*(s16 *)(p + 2)", "( *(char *)p )", "((*( (s16 *) q)))", "a->len", "s.len", "x->wide", "arg0->field_4", "f()", "*(s32 *) p", "v"]
NARROWMEM = ["u8 len;", "s16 len;", "u32 len;", "unsigned char len;", "s16 wide;", "signed   short len;"]


def variants(rng):
    t = rng.choice(["t", "temp", "v"])
    v = rng.choice(["v", "val", t])
    split = rng.random() < .7 and v != t
    load = rng.choice(LOADS)
    step = rng.choice(["1", "0x1", "2u", "10"])
    tested = rng.choice([v, v, v, t])
    op = rng.choice(["<", "<", "<="])
    bound = rng.choice(["0x41", "0x40", "3"])
    low = rng.choice(["0x40", "0", "7"])
    st = f"{t} = {load} - {step};"
    if split:
        st += f" {v} = {t};"
    else:
        v = t
        tested = rng.choice([t, t, "other"])
    clamp = rng.choice([f"if ({tested} {op} {bound}) {{ {v} = {low}; }}", f"if ({tested} {op} {bound}) {v} = {low};", f"if ({tested} {op} {bound}) {{ {rng.choice(['z', v])} = {low}; }}"])
    decls = []
    for n in {v, t}:
        if rng.random() < .93:
            decls.append(f"{rng.choice(['s32', 's32', 'int', 'u16', 'unsigned int', 's16'])} {n};")
    if rng.random() < .05 and decls:
        decls.append(decls[0])
    if rng.random() < .1:
        decls.append("s32 repair_prior;")
    body = "\n    ".join(decls + [st + rng.choice(["\n    ", " "]) + clamp])
    header = rng.choice(["", "", "struct S { " + rng.choice(NARROWMEM) + " };\n"])
    pre = rng.choice(["", "", rng.choice(NARROWMEM) + "\n"])
    if rng.random() < .05:
        body += "\n" + common.c_text(rng, 4)
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, body, pre=pre), name, header]


FUNCTIONS = {"staged_narrow_clamp.variants": variants}
