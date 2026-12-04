"""Generators for deref_member_store (tests/module_diff.py): `*P = v;` through an extern or local pointer, then a read of an extern scalar."""
from . import wave90a_shapes as w

PTYPES = ["s32", "u8", "u16", "s16", "unsigned  int", "char", "unsigned short", "int"]
SCALARS = ["D_800E4268", "gLimit", "gCount"]


def args(rng):
    name = w.pick_name(rng)
    header = []
    ptrs = rng.sample(["D_P", "gOut", "gBuf"], rng.randint(1, 2))
    for p in ptrs:
        header.append(f"extern {rng.choice(PTYPES)} *{p};" if rng.random() < .92 else f"extern {rng.choice(PTYPES)} {p};")
    scalars = rng.sample(SCALARS, rng.randint(1, 2))
    for sc in scalars:
        header.append(f"extern {rng.choice(PTYPES + ['f32', 'void'])} {sc};")
    locals_ = []
    lp = None
    if rng.random() < .4:
        lp = rng.choice(["lp", "cur"])
        locals_.append(f"{rng.choice(PTYPES)} *{lp};")
    cands = ptrs + ([lp] if lp else [])
    stmts = []
    for _ in range(rng.choice((1, 1, 2, 3))):
        target = rng.choice(cands + ["x", "nothere"])
        stmts.append(rng.choice(["*{p} = 0;", "*{p} = x + 1;", "* {p} = 3;", "*{p} == 0;", "x = *{p};", "*{p}[1] = 2;", "if (a) *{p} = 1;", "{{ *{p} = 1; }}"]).format(p=target))
        for _ in range(rng.choice((0, 0, 1, 2, 7))):
            stmts.append(rng.choice(["y = 1;", "z = 2;", "goto out;", "return;", "{", "}", "break;"]))
        sc = rng.choice(scalars)
        stmts.append(rng.choice(["if ({s} != limit)", "x = {s};", "x = {s}();", "y = {s} + 1;", "x = a{s};"]).format(s=sc))
    if rng.random() < .05:
        stmts.append("asm(\"nop\");")
    if rng.random() < .03:
        stmts.append("__repair_deref_s32 *m;")
    src = "\n".join(header) + "\n" + w.func(rng, name, locals_ + ["s32 x;", "s32 y;"] + (["s32 limit;"] if rng.random() < .5 else []), stmts)
    if rng.random() < .05:
        src = src.replace("\n", "\n\n", 1)
    return [src, w.target(rng, name)]


FUNCTIONS = {"deref_member_store.variants": args}
