"""Generators for symbol_block_copy (tests/module_diff.py): m2c's word-by-word copies out of one symbol."""


def run(rng):
    n = rng.choice([1, 2, 3, 4, 4, 4, 5, 17])
    src = rng.choice(["handler", "handler", "h2"])
    s0 = rng.choice([0, 0, 4, 0x10])
    word = rng.choice(["s32", "u32", "int", "M2C_UNK"])
    cast = rng.choice(["", "(s32) ", "(u32)  "])
    lines = []
    if rng.random() < .5:
        base = rng.choice(["0x80000080", "(void *)0x80000080", "arg0", "dst"])
        o0 = rng.choice([0, 0, 4, 8])
        for k in range(n):
            lines.append(f"    M2C_FIELD({base if base[0] != '(' else base}, {word} *, {o0 + 4 * k}) = {cast}M2C_FIELD(&{src}, {word} *, {s0 + 4 * k});")
    else:
        a0 = 0x80000000 + rng.choice([0, 0x80, 0x100])
        for k in range(n):
            lines.append(f"    D_{a0 + 4 * k:08X} = M2C_FIELD(&{src}, {word} *, {s0 + 4 * k});")
    if rng.random() < .15 and len(lines) > 2:
        lines[rng.randrange(1, len(lines))] = "    x = 1;"
    if rng.random() < .1:
        lines[0] = lines[0].replace(" = ", " = ", 1).replace(str(s0), "010", 1)
    return lines


def args(rng):
    body = []
    for _ in range(rng.randint(1, 2)):
        body += run(rng)
        if rng.random() < .5:
            body.append("    y = 2;")
    sep = rng.choice(["\n"] * 8 + ["\n\n"])
    src = ("extern s32 handler[4];\nvoid f(void *arg0, void *dst) {\n" + sep.join(body) + "\n}\n")
    if rng.random() < .1:
        src = "typedef struct { s32 w[4]; } __repair_block4;\n" + src
    return [src, rng.choice(["f"] * 14 + ["zz"])]


FUNCTIONS = {"symbol_block_copy.variants": args}
