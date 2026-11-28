"""Generators for gbi_post_increment (tests/module_diff.py): m2c's display-list command runs through a `Gfx **` parameter."""
from . import common

WORDS = ["0xDE000000", "arg1", "(s32) (a + 1)", "t1 | 4", "var_a2 << 2", "0x10", "t2", "(u32) D_80001000"]
TEMPS = ["t0", "t1", "t2", "v"]


def source(rng):
    ind = rng.choice(["    ", "\t"])
    cursor = rng.choice(["arg0", "gfxp", "g"])
    ptype = rng.choice(["Gfx", "void", "s32", "u32", "int", "Gfx"])
    out = [f"void f({ptype} **{cursor}, s32 arg1) {{"]
    out += [f"{ind}Gfx *t;", f"{ind}s32 t1;", f"{ind}s32 t2;", f"{ind}s32 v;"]
    for _ in range(rng.randint(1, 4)):
        t = rng.choice(["t", "temp_v0"])
        if rng.random() < .5:
            a = rng.choice(["t1", "t2"])
            out.append(f"{ind}{a} = {rng.choice(['arg1 + 4', '(arg1 << 2) | 3', '*arg1', 'foo(2)', 'arg1', 't2 + 1'])};")
        out.append(f"{ind}{t} = *{cursor};")
        out.append(f"{ind}*{cursor} = {t} + {rng.choice(['8'] * 12 + ['4'])};")
        for _ in range(rng.randint(0, 2)):
            out.append(f"{ind}{rng.choice(['t2', 'v', 'x'])} = {rng.choice(['arg1 + 2', '(t1) * 3', 'foo(1)', f'{t} + 1', 'D_80001000', f'*{cursor}', 't1'])};")
        w = [rng.choice(WORDS + [rng.choice(TEMPS)]), rng.choice(WORDS + [rng.choice(TEMPS)])]
        order = [0, 4] if rng.random() < .85 else [4, 0]
        for off, e in zip(order, w):
            out.append(f"{ind}M2C_FIELD({t}, {rng.choice(['s32 *', 'M2C_UNK **', 'u32 *'])}, {off}) = {e};")
            if rng.random() < .15:
                out.append(f"{ind}{rng.choice(['t2', 'v'])} = t1 + 1;")
        if rng.random() < .2:
            out.append(f"{ind}M2C_FIELD({t}, s32 *, 4) = t1;")
    if rng.random() < .15:
        out.append(common.c_text(rng, 3))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    header = rng.choice(["", "", "typedef union { int a; } Gfx;", "} Gfx ;"])
    return [source(rng), rng.choice(["f"] * 19 + ["g"]), header]


FUNCTIONS = {"gbi_post_increment.variants": variants}
