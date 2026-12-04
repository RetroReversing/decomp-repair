"""Generators for rmw_run_load_fence (tests/module_diff.py): runs of three field updates of one record."""
from . import common

KINDS = ["u8", "u8", "u8", "s8", "u16", "s32", "unsigned char", "char"]


def field(rng, base, off, kind, style):
    if style == 0:
        return f"M2C_FIELD({base}, {kind} *, 0x{off:X})"
    if style == 1:
        return f"*({kind} *)((u8 *){base} + 0x{off:X})"
    return f"(*({kind} *)((char *)({base}) + {off}))"


def update(rng, lhs, kind, k, form, tmp):
    if form == 0:
        return [f"{lhs} -= {k};"]
    if form == 1:
        return [f"{lhs} = ({kind}) ({lhs} - {k});"]
    if form == 2:
        return [f"{lhs} = {lhs} - {k};"]
    return [f"{tmp} = {lhs};", f"{lhs} = ({kind}) ({tmp} - {k});"]


def source(rng, name):
    kind = rng.choice(KINDS)
    base = rng.choice(["rec", "p"])
    style = rng.randint(0, 2)
    glob = rng.random() < .15
    offs = rng.sample([0, 1, 2, 4, 8, 0x10], 3) if rng.random() < .93 else [0, 0, 1]
    if rng.random() < .1:
        offs = [0, 1, 2]
    places = [field(rng, base, o, kind, style) for o in offs]
    if glob:
        places = rng.sample(["gA", "gB", "gC", "gA"], 3)
    k = rng.choice(["1", "2", "0x10", "0x08", "010", "3u", "-1"])
    lines, decls = [], []
    tmpn = 0
    for pl in places:
        form = rng.choice([0, 0, 1, 2, 3])
        tmp = f"t{tmpn}"
        if form == 3:
            decls.append(f"    {kind} {tmp};")
            tmpn += 1
        lines += update(rng, pl, kind, rng.choice([k, k, "1"]), form, tmp)
    if rng.random() < .25:
        lines.insert(1, "{")
        lines.insert(len(lines) - 1, "}") if rng.random() < .8 else lines.append("}")
    if rng.random() < .15:
        lines = ["do {"] + lines + ["} while (0);"]
    if rng.random() < .1:
        lines.insert(rng.randint(0, len(lines)), "x = 1;")
    ext = "".join(f"extern {kind} {g};\n" for g in ("gA", "gB", "gC")) if glob and rng.random() < .8 else ""
    extra = rng.choice(["", "", "    volatile s32 v;\n"]) if rng.random() < .1 else ""
    head = f"{ext}void {name}(u8 *{base}) {{\n{extra}" + "\n".join(decls) + "\n"
    return head + "\n".join("    " + l for l in lines) + "\n}\n"


def args(rng):
    name = rng.choice(["func_80001234", "foo"])
    src = source(rng, name if rng.random() < .96 else "other")
    return [src, name, rng.choice(["", "", "extern u8 gA;\nextern u8 gB;"])]


FUNCTIONS = {"rmw_run_load_fence.variants": args}
