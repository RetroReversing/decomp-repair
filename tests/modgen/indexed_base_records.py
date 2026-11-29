"""Generators for indexed_base_records (tests/module_diff.py): the shape of tests/test_indexed_base_records.py, a loop over
`M2C_FIELD(p, T *, i * STRIDE + k)` accesses off a symbol or a pointer local, with a stack table copy, varied."""
import random

TYPES = ["s32", "s8", "s16", "u8", "u32", "f32", "M2C_UNK", "int", "weird"]


def args(rng):
    stride = rng.choice(["0x10"] * 40 + ["0x8", "0x20", "0x20", "0x40", "010", "0"])
    base = rng.choice(["p"] * 6 + ["&gSlots", "& gSlots", "&gSlots", "&gOther"])
    lines = []
    for _ in range(rng.randint(1, 4)):
        t = rng.choice(TYPES[:6] if rng.random() < .97 else TYPES)
        stars = rng.choice(["*"] * 12 + ["**"])
        k = rng.choice(["", "", " + 0xC", " + 4", " + 8", " + 0", " + 2", " + 0x40"])
        s = stride if rng.random() < .93 else rng.choice(["0x8", "0x18"])
        idx = rng.choice(["i", "i", "(i - 1)", "(i + 1)", "j"])
        off = rng.choice([f"{idx} * {s}{k}"] * 6 + [rng.choice(["0x4C", "4", "0x14", "0x4C", "0x1C", "x + y", "00"] if rng.random() < .3 else ["0x4C", "4", "0x1C"])])
        b = rng.choice([base] * 8 + ["q", "r"])
        lines.append(f"        M2C_FIELD({b}, {t} {stars}, {off}) = {rng.choice(['0', '1', 'i'])};")
    tail = rng.choice(["", "", "    M2C_FIELD(&gSlots, s8 *, 0x4C) = 1;\n", "    M2C_FIELD(&gSlots, s8 *, 0x4C) = 1;\n", "    use(p, q);\n", "    M2C_FIELD(&gSlots, s32 *, 0x5C) = 1;\n"])
    decl_p = "" if rng.random() < .05 else "    M2C_UNK *p;\n"
    sets = rng.choice(["    p = &gSlots;\n"] * 8 + ["    p = &gOther;\n", "    p = &gSlots;\n    p = &gSlots;\n", ""])
    q_decl = "    M2C_UNK *q;\n    Block table;\n" if rng.random() < .5 else "    M2C_UNK *q;\n"
    q_set = "    q = &table;\n" if "Block table" in q_decl and rng.random() < .8 else ""
    pre = rng.choice(["extern M2C_UNK gSlots;\n", "extern M2C_UNK gSlots;\n", "", "extern M2C_UNK gOther;\n"])
    typedef = "typedef struct { s32 data[0x40]; } Block;\n" if "Block" in q_decl else ""
    src = (pre + typedef + "\nvoid load(void) {\n" + decl_p + q_decl + "    u32 i;\n\n" + sets + q_set + "    do {\n" + "\n".join(lines)
           + "\n        i += 1;\n    } while (i < 4U);\n" + tail + "}\n")
    if rng.random() < .03:
        src = "__repair_row_x\n" + src
    return [src, rng.choice(["load"] * 20 + ["missing"])]


FUNCTIONS = {"indexed_base_records.variants": args}
