"""Generators for unsigned_mask_modulo (tests/module_diff.py): glyph-style code with masks, remainders and wrapping counters on typed locals."""
from . import common

TYPES = ["u8", "u16", "u32", "unsigned", "u8", "u16", "u8", "u16", "u32", "unsigned", "unsigned int", "unsigned  short", "s32", "int", "char", "s16", "u8 *", "unsigned long"]
VARS = ["c", "i", "idx", "n", "x"]
KS = ["0xF", "15", "7", "3", "0xff", "0x1F", "0x10000", "0xFFFF", "16", "8", "4", "5", "6", "0x0F", "010", "00", "0", "1", "0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF", "99999999999999999999999999999999999999999999"]


def expr(rng, v):
    k = rng.choice(KS if rng.random() < .1 else KS[:12])
    op = rng.choice(["&", "%", "&", "%", "&", "%", "&&"])
    left = rng.choice([v, v, v, "p." + v, "*" + v, "&" + v, "a" + v])
    return rng.choice([f"({left} {op} {k})", f"{left} {op} {k}", f"{left}{op}{k}", f"{left} {op} {k} | 1", f"2 * {left} {op} {k}", f"{left} {op} {k}u"])


def wrap(rng, v):
    return f"{v} = ({v} + 1) {rng.choice(['&', '%'])} {rng.choice(KS[:12])};"


def source(rng):
    v = rng.choice(VARS)
    ty = rng.choice(TYPES) if rng.random() < .85 else "u8"
    params = rng.choice([f"{ty} {v}", f"s32 a, {ty} {v}", f"{ty} {v}, s32 w"])
    decl = rng.choice([f"    {ty} {v};\n", f"    {ty} {v}, other;\n", "", f"    {ty} {v} = 0;\n", f"    return {v};\n"])
    lines = []
    for _ in range(rng.randint(1, 5)):
        k = rng.random()
        if k < .45:
            lines.append(f"    s = {expr(rng, v)} * w;")
        elif k < .55:
            lines.append(f"    {v} = {expr(rng, v)};")
        elif k < .75:
            lines.append("    " + wrap(rng, v))
        elif k < .8:
            lines.append(f"    /* {expr(rng, v)} */ // {wrap(rng, v)}")
        elif k < .9:
            lines.append(f"    foo({expr(rng, v)}, {expr(rng, v)});")
        else:
            lines.append("    " + common.c_text(rng, 4))
    name = rng.choice(["func_80001234", "foo"])
    if rng.random() < .5:
        return name, f"void\n{name}({params})\n{{\n{decl}" + "\n".join(lines) + "\n}\n"
    return name, f"void {name}({params}) {{\n{decl}" + "\n".join(lines) + "\n}\n"


def variants(rng):
    name, src = source(rng)
    return [src, name if rng.random() < .96 else "zzz"]


FUNCTIONS = {"unsigned_mask_modulo.variants": variants}
