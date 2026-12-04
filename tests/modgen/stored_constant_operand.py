"""Generators for stored_constant_operand (tests/module_diff.py): a literal stored into a member or cell, then used as a factor."""

HEADER = "typedef struct { s16 scale, scaleY; u8 flag; u16 type; s32 big; u8 *ptr; s16 arr[2]; } Ent;\n"
VALUES = ["0x6000", "0x6000", "24576", "0x9000", "0x80", "0x7fff", "3", "1", "0x12345678", "0xFFFFFFFF", "100", "2"]


def lvalue(rng):
    base = rng.choice(["self", "self", "p", "q"])
    k = rng.random()
    if k < .45:
        return f"{base}->{rng.choice(['scale', 'scaleY', 'flag', 'type', 'big', 'ptr', 'arr'])}"
    if k < .55:
        return f"{base}.{rng.choice(['scale', 'flag', 'big'])}"
    if k < .8:
        return f"M2C_FIELD({base}, {rng.choice(['s16', 'u16', 's32', 'u8', 's8', 'f32', 'u32'])} *, {rng.choice(['0xC', '0x6A', '0', '4'])})"
    return f"*({rng.choice(['s16', 'u8', 's32', 'u16'])} *)((s8 *){base} + {rng.choice(['0xC', '8', '0x10'])})"


def use(rng, value):
    v = rng.choice([value, value, value, "0x6000", "7"])
    return rng.choice([f"size = sizes[self->type] * {v};", f"size = {v} * x;", f"size = x * {v};", f"size = x / {v};", f"size = x % {v};",
                       f"size = x + {v};", f"size = (x) * {v};", f"size = {v} * (y + 1);", f"size = a[i]*{v};", f"size = {v}u * x;"])


def args(rng):
    value = rng.choice(VALUES)
    lines = []
    targets = [lvalue(rng) for _ in range(rng.randint(1, 2))]
    lines.append("    " + " = ".join(targets) + f" = {value}" + rng.choice([";", ";", "u;"]))
    for _ in range(rng.randint(0, 3)):
        lines.append("    " + rng.choice(["g(x);", "x = 1;", "self->flag = 1;", "y = self->scale;", f"{targets[0]} = 5;", "self = p;", "p++;", "x += 2;"]))
    for _ in range(rng.randint(1, 3)):
        lines.append("    " + use(rng, value))
        if rng.random() < .3:
            lines.append("    " + rng.choice(["h(size);", "x = f(y);", "y = x;"]))
    src = HEADER + "extern s32 sizes[];\nvoid f(Ent *self, Ent *p, void *q) {\n    u32 size;\n    s32 x;\n    s32 y;\n" + "\n".join(lines) + "\n    g(size);\n}\n"
    header = "" if rng.random() < .8 else HEADER
    if header:
        src = src.replace(HEADER, "", 1)
    return [src, rng.choice(["f"] * 12 + ["h"]), header]


FUNCTIONS = {"stored_constant_operand.variants": args}
