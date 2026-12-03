"""Generators for square_sum_steps: squared distances written as one expression (m2c style)."""
from . import common

NAMES = ["func_80001000", "nearest", "f"]


def sq(var, shift):
    return f"(((u32) ({var} * {var})) >> {shift})"


def source(rng, name):
    names = ["dist", "dx", "dy", "best", "range", "t"]
    tgt, a, b, rg = rng.sample(names, 4)
    sh = rng.choice(["12", "12", "8", "0x10"])
    lines = [f"u32 {name}(Obj *self, Obj *other, u32 {rg}) {{"]
    decl = [f"    u32 {tgt};", f"    s32 {a};", f"    {rng.choice(['s32', 'u32', 'int'])} {b};"]
    if rng.random() < 0.6:
        decl.append("    u32 best2;")
    if rng.random() < 0.1:
        decl = [d.replace("u32 " + tgt, "s32 " + tgt) for d in decl]
    lines += decl
    if rng.random() < 0.7:
        lines.append(f"    best2 = ((u32) ({rg} * {rg})) >> {sh};")
    if rng.random() < 0.15:
        lines.append(f"    best2 = ((u32) ({rg} * {rg})) >> {rng.choice(['3', 'k'])};")
    lines.append(f"    {a} = self->x - other->x;")
    if rng.random() < 0.15:
        lines.append(f"    {a} = 0;")
    if rng.random() < 0.25:
        lines.append(rng.choice(["    if (self) {", "    g();", "    {"]))
    lines.append(f"    {b} = self->y - other->y;")
    join = rng.choice([f"{sq(a, sh)} + {sq(b, sh)}", f"{sq(a, sh)} + {sq(b, '4')}", f"{sq(a, sh)} + {sq(a, sh)}",
                       f"{sq(a, sh)} - {sq(b, sh)}"])
    lines.append(f"    {tgt} = {join};")
    if rng.random() < 0.3:
        lines.append(f"    g({a});")
    if rng.random() < 0.15:
        lines.append(f"    do {{ {tgt} += 1; }} while (0);")
    lines.append(f"    return {tgt};")
    if rng.random() < 0.1:
        lines.append("    " + common.c_text(rng, 3).replace("\n", " "))
    lines.append("}")
    s = "\n".join(lines) + "\n"
    if rng.random() < 0.1:
        s = s.replace("    {\n", "", 1)
    return s


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.95 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"square_sum_steps.variants": args}
