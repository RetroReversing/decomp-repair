"""Generators for adjacent_cast_store_swap (tests/module_diff.py): neighbouring `*((T *) (base + off)) = value;` stores."""


def store(rng, ind, base, off, ty):
    form = rng.random()
    if form < .5:
        addr = f"((char *) {base}) + 0x{off:x}"
        return f"{ind}*(({ty} *) ({addr})) = {value(rng, base)};"
    if form < .65:
        return f"{ind}*(({ty} *) (((char *) {base}) + {off})) = {value(rng, base)};"
    if form < .8:
        return f"{ind}*(({ty} *) inline_fn1((char *) {base}, 0x{off:x})) = {value(rng, base)};"
    if form < .93:
        return f"{ind}((__repair_rec_{off}_{rng.choice(['s16', 'u16', 's32', 'u32', 'f32', 'u8'])} *) {base})->f = {value(rng, base)};"
    return f"{ind}*(({ty} *) ((char *) {base} + {off})) = 1;"


def value(rng, base):
    return rng.choice(["0", "1", "v", "*(u16 *)(((char *) q) + 0x24)", "foo(v)" if rng.random() < .3 else "v", f"*(s32 *)(((char *) {base}) + 0x10)",
                       f"*(s32 *)(((char *) {base}) + 0x12)", f"*(s32 *)(((char *) {base}) + {rng.choice([8] * 40 + ['08'])})", "0", "v", "1", "inline_fn2((char *) q, 8)", "(s16) v"])


def args(rng):
    ind = "    "
    n = rng.randint(1, 5)
    offs = []
    lines = []
    for _ in range(n):
        base = rng.choice(["p"] * 8 + ["q"])
        off = rng.choice([0x10, 0x14, 0x20, 0x178, 0x17c, 0x30, 4, 0x12] if rng.random() < .85 else [0x12, 0x11, 0x16])
        ty = rng.choice(["s16", "u16", "s32", "u32", "u8", "float", "s32", "s32", "u16"])
        lines.append(store(rng, ind, base, off, ty))
        if rng.random() < .1:
            lines.append(f"{ind}x = 1;")
    body = "\n".join(lines)
    return [f"void f(char *p, char *q, s32 v) {{\n{ind}s32 x;\n{body}\n}}\n", rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"adjacent_cast_store_swap.variants": args}
