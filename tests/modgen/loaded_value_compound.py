"""Generators for loaded_value_compound (tests/module_diff.py): `t = obj->x; obj->x = ((c - t) * k) + t;` updates, with and without a following test."""

TYPES = ["f32", "s32", "u16", "s16", "f64", "u8", "unsigned int"]


def site(rng, k):
    ty = rng.choice(TYPES[:3] * 3 + TYPES)
    t, r = f"temp_{k}", f"res_{k}"
    place = rng.choice([f"M2C_FIELD(obj, {ty} *, 0x{k + 3:X})", f"*({ty} *)(base + {k})", f"g_{k}", f"M2C_FIELD(obj, {ty} *, -{k})", f"obj->x{k}"])
    kind = rng.random()
    expr = rng.choice([f"((3.0f - {t}) * 0.4f) + {t}", f"{t} + ({t} >> 2)", f"({t} * 2) - {t}", f"{t} - (3 * {t})", f"{t} | 4", f"4 & {t}", f"(({ty}) ({t} + 1))", f"f({t}) + {t}", f"{t} + other", f"{t} = 1"])
    decls = [f"    {ty} {t};"]
    if place.startswith("g_"):
        decls.append(f"extern {ty} {place};")
    body = [f"    {t} = {place};"]
    if kind < .6:
        body.append(f"    {place} = {expr};")
    else:
        decls.append(f"    {ty} {r};")
        body += [f"    {r} = {expr};", f"    {place} = {r};", f"    if ({r} > 2) {{", f"        n++;", "    }"]
        if rng.random() < .3:
            body[-2] = f"        n += {r};"
    if rng.random() < .1:
        body.append(f"    z = {t};")
    return decls, body


def args(rng):
    decls, body = [], []
    for k in range(rng.randint(1, 3)):
        d, b = site(rng, k)
        decls += d
        body += b
    pre = [d for d in decls if d.startswith("extern")]
    decls = [d for d in decls if not d.startswith("extern")]
    if rng.random() < .1:
        decls = decls[1:]
    if rng.random() < .15:
        body = ["    if (c) {"] + ["    " + b for b in body] + ["    }"]
    src = "\n".join(pre) + "\nvoid f(s32 *obj, char *base) {\n    s32 n;\n    s32 z;\n" + "\n".join(decls) + "\n" + "\n".join(body) + "\n}\n"
    return [src, rng.choice(["f"] * 14 + ["zz"])]


FUNCTIONS = {"loaded_value_compound.variants": args}
