"""Generators for compound_global_update_repairs (tests/module_diff.py): m2c's `t = G - x; v = t; G = t;` and the
load / update / store of a byte flag (`a = *m; b = G; a |= 1; b |= 1; *m = a; G = b;`)."""

NAMES = ["D_80001000", "gCount", "G", "flags", "*m", "p->f", "*(u8 *)0x10", "x", "t", "v", "temp", "a", "b"]
IDS = ["D_80001000", "gCount", "G", "flags", "t", "v", "temp", "a", "b", "x"]


def compound(rng):
    t, g, v = rng.choice(IDS), rng.choice(IDS), rng.choice(IDS)
    op = rng.choice(["-", "+", "|", "&", "^", "-", "-"])
    x = rng.choice(["x", "3", "arg0 * 2", "foo + 1", t, "bar"])
    pre = rng.choice(["", "register ", "register "])
    lines = [f"    {pre}{t} = {g} {op} {x};"]
    if rng.random() < .7:
        lines.append(f"    {pre}{v} = {t};")
    lines.append(f"    {g} = {rng.choice([t, t, t, 'other'])};")
    if rng.random() < .3:
        lines.append(f"    use({rng.choice([t, v, 'z'])});")
    return lines


def split(rng):
    lines = []
    regs = ["a", "b", "c"]
    locs = rng.sample(["*m", "G", "p->f", "H", "*q"], rng.randint(1, 3))
    ind = "    "
    loads, ups, stores = [], [], []
    for r, loc in zip(regs, locs):
        loads.append(f"{ind}{r} = {loc};")
        op = rng.choice(["|=", "&=", "^=", "+=", "="])
        rhs = rng.choice(["1", "0x10", "~1", f"({r} | 4) & ~1", f"{r} | 2", "3"])
        ups.append(f"{ind}{r} {op} {rhs};")
        stores.append(f"{ind}{loc} = {r};")
    for part in (loads, ups, stores):
        if rng.random() < .3:
            rng.shuffle(part)
    lines += loads + ([""] if rng.random() < .1 else []) + ups
    if rng.random() < .15:
        lines.append(f"{ind}foo();")
    lines += stores
    if rng.random() < .3:
        lines.append(f"{ind}use({rng.choice(regs)});")
    return lines


def args(rng):
    lines = ["void func_case(s32 *m, s32 arg0) {", "    s32 t;", ""]
    for _ in range(rng.randint(1, 3)):
        lines += rng.choice([compound, split, split])(rng)
    if rng.random() < .1:
        lines.append("#define X")
    lines.append("}")
    return ["\n".join(lines) + "\n", rng.choice(["func_case"] * 30 + ["none"])]


def split_args(rng):
    return args(rng)


FUNCTIONS = {"compound_global_update_repairs.variants": args, "compound_global_update_repairs.split_variants": split_args}
