"""Generators for byte_index_local (tests/module_diff.py)."""


def args(rng):
    v = rng.choice(["i", "slot", "idx"])
    lines = []
    t = rng.choice(["s32", "s32", "u8", "int", "u8 *", "unsigned int", "return"])
    form = rng.choice(["init", "init", "plain", "plain2"])
    if form == "init":
        lines.append(f"  {t} {v} = arg0;")
    elif form == "plain":
        lines += [f"  {t} {v};", f"  {v} = arg0;"]
    else:
        lines += [f"  {t} {v};", f"  {v} = arg0;", f"  {v} = {v} + 1;"] if rng.random() < .3 else [f"  {t} {v};"]
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice(["  u8 *p = &D_800E0000;", "  s32 q = 5;", "  r = g(1);", "  s32 w = f(2);", "  r = 7;", "  p2 = tbl;", "  if (x) {"]))
    scales = [rng.choice(["* 4", "* 4", "<< 2", "* 2", "* 8", "<<1", "* 3", "<< 9", "* 16"]) for _ in range(rng.randint(1, 4))]
    for k, sc in enumerate(scales):
        n = rng.choice(["D_800E076B", "D_800E076A", "tbl"])
        vv = v if rng.random() < .9 else "other"
        lines.append(f"  x{k} = {n}[{vv} {sc}];")
    if rng.random() < .15:
        lines.append(f"  {v}++;")
    if rng.random() < .1:
        lines.insert(1, f"  s32 {v}_scaled;")
    src = "void handler(s32 arg0)\n{\n" + "\n".join(lines) + "\n}\n"
    return [src, rng.choice(["handler"] * 15 + ["nope"])]


FUNCTIONS = {"byte_index_local.variants": args}
