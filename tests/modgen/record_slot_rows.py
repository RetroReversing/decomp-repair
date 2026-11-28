"""Generators for record_slot_rows: byte-array tables read as `table[i * 24]`, M2C_FIELD/FIELD macro reads and `*(T *)(table + i * 12)`."""


def read(rng, table, typ, stride, kind):
    idx = rng.choice(["i", "(e & 0xFFFF)", "call(x)", "j + 1", "k++", "(a)"])
    k = rng.random()
    if k < .3 and kind in ("u8", "s8", "char"):
        return f"{table}[{idx} * {stride}]"
    if k < .6:
        return f"M2C_FIELD({table}, {typ}, {idx} * {stride})"
    if k < .8:
        return f"FIELD({table}, {typ}, ({idx}) * {stride})"
    base = rng.choice([f"*({typ} *)({table} + {idx} * {stride})", f"*({typ} *)(({'char *'}){table} + ({idx}) * {stride})", f"(*({typ} *)({table} + {idx} * {stride}))",
                       f"*({typ}*)({table}+{idx}*{stride})"])
    return base


def args(rng):
    tables = []
    lines = []
    for n in range(rng.randint(1, 3)):
        kind = rng.choice(["u8", "u8", "s16", "s32", "u16", "f32", "int", "char"])
        table = f"tab{n}"
        arr = rng.choice(["[]", "", "[0x10]", "[ 4 ]", "[]"])
        lines.append(f"{rng.choice(['', '', '  '])}extern {kind} {table}{arr};")
        tables.append((table, kind, rng.choice([24, 12, 8, 0x10, 6, 2, 3, "08"])))
    macro = rng.choice(["#define FIELD(base, type, offset) (*(type *)((char *)(base) + (offset)))\n", "", "#define FIELD(a,b,c) ((*(b *)((char *)a + c)))\n"])
    body = []
    for table, kind, stride in tables:
        typ = rng.choice([kind, kind, "s32", "u8"])
        for _ in range(rng.randint(1, 3)):
            body.append(f"    x = {read(rng, table, typ, stride, kind)};")
        if rng.random() < .15:
            body.append(f"    y = &{table};")
        if rng.random() < .1:
            body.append(f"    z = {table}[3];")
    src = "\n".join(lines) + "\n" + macro + "void f(int i) {\n" + "\n".join(body) + "\n}\n"
    return [src, "f"]


FUNCTIONS = {"record_slot_rows.variants": args}
