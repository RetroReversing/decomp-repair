"""Generators for global_offset_records (tests/module_diff.py): m2c initialisers reading one symbol through aliases, M2C_FIELD and indexed byte accesses."""
from . import common

SYMBOLS = ["D_80001000", "D_8010ABCD", "gTable", "D_80001000", "D_x"]
TYPES = ["s16", "s32", "f32", "u8", "s8", "u16", "M2C_UNK", "M2C_UNK16", "u64", "foo"]


def offsets(rng, stride):
    base = rng.choice([0x2108, 0x100, 0, 0x10, "0x2108"])
    base = base if isinstance(base, str) else rng.choice([hex(base), str(base)])
    return base


def source(rng, name):
    sym = rng.choice(SYMBOLS)
    alias = rng.choice(["temp", "temp_a0", "p"])
    stride = rng.choice([0x28, 0x40, 0x30, 0x20, 0x28, 0x40, 0x18, 0])
    base_n = rng.choice([0x2108, 0x100, 0, 0x10])
    lines = []
    decl = rng.choice(["extern s32 %s;", "extern u8 %s[];", "extern u8 %s[16];", "extern int %s;", "extern void *%s;"]) % sym
    use_alias = rng.random() < .8
    fixed = {}
    for off in rng.sample([0, 4, 8, 0xC, 0x10, 0x14, 0x18], rng.randint(3, 5)):
        fixed[off] = (rng.choice(["s32", "f32", "s32"] if rng.random() < .9 else TYPES), rng.choice(["*"] * 6 + ["**"]))
    fixed.setdefault(0, ("s32", "*"))
    for off, (t, stars) in list(fixed.items()) * 2:
        o = hex(off) if rng.random() < .5 else str(off)
        if rng.random() < .03:
            o = rng.choice(["010", "-4", "0x1"])
        who = alias if use_alias and rng.random() < .97 else "&" + rng.choice([sym, " " + sym])
        lines.append(f"    M2C_FIELD({who}, {t} {stars}, {o}) = {rng.choice(['3', 'x', '1.0f'])};")
    rng.shuffle(lines)
    if use_alias:
        lines.insert(0, f"    {alias} = (char *)&{sym} + {rng.choice([hex(base_n), str(base_n)])};")
    if rng.random() < .35:
        idx = rng.choice(["i", "(i & 0xFF)", "((i))", "j + 1", "3"])
        lines.append(f"    *((char *)&{sym} + {hex(base_n)} + ({idx} * {hex(stride) if stride else 0})) = {rng.choice(['0', '1'])};")
    if rng.random() < .07:
        lines.append(f"    y = {sym};")
    if rng.random() < .2:
        lines.append(f"    {rng.choice(['void', 'char', 'u8', 's16'])} *{alias};" if rng.random() < .5 else "    " + common.c_text(rng, 3))
    decls = [f"    {rng.choice(['void', 'char', 'u8', 's16'])} *{alias};"] if use_alias and rng.random() < .8 else []
    if rng.random() < .1:
        lines.append(f"    {alias}2 = (char *)&{sym} + 4;")
    pre = (decl + "\n") if rng.random() < .85 else ""
    pre += rng.choice(["", "typedef int OffsetRow;\n"]) if rng.random() < .05 else ""
    return f"{pre}void {name}(s32 arg0) {{\n" + "\n".join(decls + lines) + "\n}\n"


def args(rng):
    name = rng.choice(["func_80001234", "foo"])
    header = rng.choice(["", "", "", "extern u8 D_80001000[];", "gTable", "/* D_80002108 */", "D_80003108"])
    return [source(rng, name), name if rng.random() < .95 else "other", header]


FUNCTIONS = {"global_offset_records.variants": args}
