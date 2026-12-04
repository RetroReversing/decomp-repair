"""Generators for stored_member_readback (tests/module_diff.py): a narrow member stored from a local, then masked or cast reads of
the local in later statements and conditions (tests/test_stored_member_readback.py), with fences, other members and calls between."""
from .common import mutate

KINDS = ["s8", "u8", "s16", "u16"]
MASK = {"s8": "0xFF", "u8": "0xFF", "s16": "0xFFFF", "u16": "0xFFFF"}
WIDE = ["s32", "u32", "s16", "u8"]


def target(rng, base, kind, off):
    return rng.choice([f"*({kind} *)((char *){base} + {hex(off)})", f"(*({kind} *)((char *)({base}) + {hex(off)}))", f"M2C_FIELD({base}, {kind} *, {hex(off)})",
                       f"*({kind} *)(({base}) + {off})", f"*(({kind} *) ({base}))", f"*({kind} *)((s8 *){base} + {off})"])


def readers(rng, local, kind):
    m = MASK[kind]
    return rng.choice([f"({local} & {m})", f"({local} & {m.lower()})", f"({local} & 65535)", f"({local} & 255)", f"(u16) {local}", f"(s16) {local}", f"(u8) {local}", f"(s8) {local}",
                       f"(unsigned char) {local}", f"(short) {local}", f"{local}", f"{local} + 1", f"{local}[1]", f"{local}++", f"f({local})", f"({local} & 0xFF00)"])


def args(rng):
    kind = rng.choice(KINDS)
    base = rng.choice(["arg0", "p"])
    off = rng.choice([0x6A, 0x77, 4, 8])
    local = "t"
    ltype = rng.choice([kind, kind, "s32", "u32", "s16", "u8"])
    value = rng.choice([local] * 5 + [f"({kind}) {local}", f"(s8) {local}", f"(u16) {local}", "5", f"{local} + 1"])
    lines = []
    if rng.random() < .3:
        lines.append(f"x = {rng.randint(0, 3)};")
    store = f"{target(rng, base, kind, off)} = {value};"
    lines.append(store)
    for _ in range(rng.randint(0, 3)):
        k = rng.random()
        if k < .3:
            lines.append(f"{target(rng, rng.choice([base, base, 'q']), rng.choice(WIDE), rng.choice([off, off + 2, off + 4, 0x34, 0x20, off - 2]))} = {rng.choice(['n', '0', 'x'])};")
        elif k < .75:
            lines.append(rng.choice(["a", "next", "low", "n"]) + " = " + readers(rng, local, kind) + rng.choice(["", " % 5U", " * 2"]) + ";")
        elif k < .9:
            lines.append(rng.choice(["x = 1;", "n = 2;", "n += 3;", "n++;"]))
        else:
            lines.append(rng.choice(["other();", f"{local} = 0;", "*p = 0;", "y = g(x);"]))
    if rng.random() < .75:
        lines.append(f"if ({rng.choice(['limit < ', '(*(s32 *)((char *)arg0 + 0x38)) + 0x20 < ', '', 'n > '])}{readers(rng, local, kind)}) {{")
        lines.append("    other(arg0);")
        lines.append("}")
    if rng.random() < .35:
        i = rng.randrange(len(lines))
        j = min(len(lines), i + rng.randint(1, 3))
        lines = lines[:i] + ["do {"] + lines[i:j] + ["} while (0);"] + lines[j:]
    decl = [f"{ltype} {local};", "s32 x;", "s32 n;", "s32 a;", "s32 next;", "u8 low;", "s32 limit;", "s32 y;"]
    body = "\n".join("    " + l for l in decl + [""] + lines)
    src = f"void func(void *arg0, char *p, char *q) {{\n{body}\n}}\n"
    src = mutate(rng, src, [("s16 t;", "s32 t;"), ("(char *)", "(u8 *)"), ("volatile", "volatile")], rounds=(0, 0, 0, 1))
    return [src, rng.choice(["func"] * 30 + ["nope"])]


FUNCTIONS = {"stored_member_readback.variants": args}
