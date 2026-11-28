"""Generators for offset_cursor_indexed_loop: m2c's do/while over a global table by a byte-offset cursor."""
from . import common

TYPES = ["s32", "u32", "u8", "s16", "f32", "unsigned s32", "u16", "s8", "double"]
WIDTH = {"s32": 4, "u32": 4, "u8": 1, "s16": 2, "f32": 4, "unsigned s32": 4, "u16": 2, "s8": 1, "double": 8}
SHIFT = {1: 0, 2: 1, 4: 2, 8: 3}


def read(rng, cursor, ty, table):
    amp = "&" if rng.random() < .85 else ""
    form = rng.random()
    if form < .55:
        return f"*({ty} *)({cursor} + {amp}{table})"
    if form < .7:
        return f"*({ty} *)({amp}{table} + {cursor})"
    if form < .85:
        return f"*({ty} *)((u8 *){amp}{table} + {cursor})"
    return f"M2C_FIELD({amp}{table}, {ty} *, {cursor})"


def source(rng):
    ty = rng.choice(TYPES)
    size = WIDTH[ty] if rng.random() < .92 else rng.choice([1, 2, 4, 8])
    n = rng.randint(2, 9)
    start = rng.choice([0, 0, 0, 1, 2, n + 1, 3])
    cursor_start = start * size if rng.random() < .9 else start * size + 1
    out = ["void f(void) {", "    s32 acc;", "    s32 temp;", "    s32 n;"]
    if rng.random() < .8:
        out.append("    s32 cursor;")
    out.append("    acc = 0;")
    if rng.random() < .15:
        out.append("    extra = 1;")
    mulform = rng.choice([f"{start} * {size}", f"{cursor_start}", f"{start} << {SHIFT[size]}", f"({start} * {size})"])
    if rng.random() < .1:
        mulform = f"0{rng.randint(1, 7)}"
    out.append(f"    cursor = {mulform};")
    out.append(f"    n = {start};")
    out.append("    do {")
    for _ in range(rng.randint(1, 2)):
        out.append(f"        temp = {read(rng, 'cursor', ty, 'TABLE')};")
        out.append("        acc |= temp;")
    if rng.random() < .1:
        out.append("        if (acc) { acc = 1; }")
    if rng.random() < .1:
        out.append("        use(cursor);")
    out.append(rng.choice(["        n += 1;", "        n++;", "        ++n;"]))
    if rng.random() < .85:
        step = rng.choice([f"n * {size}", f"n << {SHIFT[size]}", f"(n * {size})"])
    else:
        step = rng.choice([f"n * {rng.choice([1, 2, 4, 8])}", "m * 4"])
    out.append(f"        cursor = {step};")
    out.append(f"    }} while ({rng.choice(['(u32) n', 'n', '(s32)n', 'k'])} < {n}{rng.choice(['', 'U', 'u'])});")
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["z"])]


FUNCTIONS = {"offset_cursor_indexed_loop.variants": variants}
