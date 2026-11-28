"""Generators for loop_index_inline_guard (tests/module_diff.py): a masked copy loop with an optional identical-arm guard."""
from . import common


def arm(rng, c, idx, mask, ind, form):
    inc = f"{c} += 1;" if form else f"{c} = {c} + 1;"
    stores = rng.choice([f"D[{idx}] = S[{idx}];", f"D[ {idx} ] = S[{idx}];", f"x = {idx};", f"*(p + {idx}) = 0;", f"D[{idx}] = 1; E[{idx}] = 2;"])
    last = rng.choice([f"{idx} = {c} & {mask};", f"{idx} = ({c} & {mask});", f"{idx} = {c} & {mask}"])
    parts = [inc, stores, last + ("" if last.endswith(";") else ";")]
    r = rng.random()
    if r < .08:
        parts = parts[:2]
    elif r < .14:
        parts.insert(1, f"{c} = 3;")
    elif r < .18:
        parts.insert(1, "if (z) { z = 1; }")
    return ("\n" + ind * 3).join([""] + parts) + "\n" + ind * 2


def source(rng):
    c = rng.choice(["cnt", "C"])
    idx = rng.choice(["idx", "IDX"])
    mask = rng.choice(["0xFF", "0xff", "255", "0x1F"])
    ind = "    "
    form = rng.random() < .7
    guard = rng.random() < .75
    out = []
    for gname in ["gA", "gB"][:rng.randint(0, 2)]:
        out.append(f"extern {rng.choice(['u8', 's32', 'float', 'volatile u8'])} {gname};")
    out.append("void f(s32 q) {")
    if rng.random() < .85:
        out.append(f"{ind}{rng.choice(['u8', 's32'])} {idx};")
    pre = f"{idx} = {c} & {mask};" if rng.random() < .93 else f"{idx} = {c} & 0x3;"
    out.append(ind + pre)
    if rng.random() < .3:
        out.append(f"{ind}{rng.choice(['gA', 'gB'])} = 1;")
    a1 = arm(rng, c, idx, mask, ind, form)
    a2 = a1 if rng.random() < .9 else arm(rng, c, idx, mask, ind, form)
    if guard:
        cond = rng.choice(["var_v1", "flag", "gA"])
        body = f"if ({cond}) {{{a1}}} else {{{a2}}}" if rng.random() < .95 else f"if ({cond}) {{{a1}}}"
    else:
        body = a1
    out.append(f"{ind}do {{ {body} }} while (S[{c} & {mask}] != 0);" if rng.random() < .95 else f"{ind}do {{ {body} }} x = 1;")
    if rng.random() < .2:
        out.append(f"{ind}{idx} = 0;")
    out.append("}")
    if rng.random() < .05:
        out.append(common.c_text(rng, 4))
    return "\n".join(out)


def variants(rng):
    header = None if rng.random() < .02 else rng.choice(["extern u8 gB;\nextern s32 gA;", "", "extern volatile const u16 gA;", "extern float gB;"])
    return [source(rng), rng.choice(["f"] * 19 + ["g"]), header]


FUNCTIONS = {"loop_index_inline_guard.variants": variants}
