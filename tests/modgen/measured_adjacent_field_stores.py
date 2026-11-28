"""Generators for measured_adjacent_field_stores: M2C_FIELD store pairs with assembly rows that want the order reversed."""
HEADER = 'typedef signed char s8; typedef signed short s16; typedef signed int s32;\ntypedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32;'
OPS = {"s8": "sb", "u8": "sb", "s16": "sh", "u16": "sh", "s32": "sw", "u32": "sw"}


def args(rng):
    t1, t2 = rng.choice(list(OPS)), rng.choice(list(OPS))
    o1, o2 = rng.choice([0, 4, 8, 12, 0x10, 13]), rng.choice([0, 2, 8, 12, 0x14, 13])
    v1 = rng.choice(["value", "14", "0x10", "other", "v2"])
    v2 = rng.choice(["value", "14", "0x20", "other", "v2"])
    macro = rng.choice(["(*(type_ptr)((s8 *)(expr) + (offset)))"] * 9 + ["(*(type_ptr)((u8 *)(expr) + (offset)))"])
    header = HEADER
    if rng.random() < .1:
        header = header.replace("s16", "s17")
    base = rng.choice(["obj"] * 6 + ["o2"])
    params = rng.choice([f"void *obj, s32 value, s32 other, int v2", f"s32 value, s32 other, int v2",
                         f"void *obj, void *o2, s32 value, u32 other, unsigned int v2"])
    extra = rng.choice(["", "", "", "    take(&value);\n", "    use(&obj);\n", "    x = 1;\n"])
    body = (extra + f"    M2C_FIELD({base}, {t1} *, {o1}) = {v1};\n    M2C_FIELD({base if rng.random() < .9 else 'obj'}, {t2} *, {o2}) = {v2};\n")
    if rng.random() < .1:
        body = body.replace(";\n", "; /* c */\n", 1)
    src = f"#define M2C_FIELD(expr, type_ptr, offset) {macro}\nvoid f({params}) {{\n{body}}}\n"
    if rng.random() < .05:
        src = src.replace("void f(", "volatile void f(")
    def asm(op, off, reg):
        return f"{op} {reg}, {off}($a2)"
    a, b = asm(OPS[t1], o1, "$v0"), asm(OPS[t2], o2, "$s2")
    shape = rng.random()
    if shape < .7:
        rows = [("o", b, a), ("o", a, b)]
    elif shape < .8:
        rows = [("o", a, a), ("o", b, b)]
    elif shape < .9:
        rows = [("o", b, a), ("o", a, b), ("", "", "")]
    else:
        rows = [("o", f"{OPS[t2]} $s2, 0x{o2:x}($a2)", a), ("o", a, f"{OPS[t2]} $s2, 0x{o2:x}($a2)")]
    if rng.random() < .1:
        rows = rows[:1]
    return [src, "f", header, rows]


FUNCTIONS = {"measured_adjacent_field_stores.variants": args}
