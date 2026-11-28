"""Generators for constant_store_early_local.variants: m2c functions with a float conversion followed by literal stores."""


def store(rng, off, val, ty="s16"):
    base = rng.choice(["rec", "arg0", "obj->p"])
    return f"    *(({ty} *) ((({rng.choice(['char', 'char'])} *) {base}) + 0x{off:X})) = {val};"


def variants(rng):
    fv = rng.choice(["temp_fv", "f"])
    dest = rng.choice(["var_v1", "x"])
    lines = ["void f(void *rec, f32 height) {", f"    {rng.choice(['f32', 'float', 'f64', 's32'])} {fv};", "    s32 var_v1;", "    s32 x;"]
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice(["    y = 1;", "    g(2);", "    z = z + 1;", "    if (y) {", "    }", "    // note"]))
    if rng.random() < .9:
        lines.append(f"    {fv} = (2.0f * height) - 44.0f;")
    for _ in range(rng.randint(0, 2)):
        lines.append(rng.choice(["    y = 1;", "    w = w * 2;", "    h(y);"]))
    cast = rng.choice(["u32", "s32", "u16", "s16", "u8", "s8", "int"] if rng.random() < .15 else ["u32", "s32"])
    lines.append(f"    {dest} = ({cast}) {fv};")
    for _ in range(rng.randint(0, 4)):
        r = rng.random()
        if r < .55:
            v = rng.choice(["0x20", "32", "0", "0x8000", "0X10", "1u", "0x7FFF", "5", "010"] if rng.random() < .2 else ["0x20", "0x30", "5", "1"])
            lines.append(store(rng, rng.choice([0x20, 0x22, 0x24]), v, rng.choice(["s16", "u8", "s32", "u16"])))
        elif r < .75:
            lines.append(store(rng, 0x22, rng.choice([dest, "(s16) " + dest, "x"])))
        elif r < .85:
            lines.append(rng.choice(["    g(1);", "    if (a) {", "    }", "    y = w;"]))
        else:
            lines.append(f"    {dest} = {dest} + 1;")
    lines.append("}")
    src = "\n".join(lines) + "\n"
    if rng.random() < .04:
        src = src.replace("s32 x;", "s32 x;\n#if 1")
    if rng.random() < .04:
        src = src.replace("cst_", "cst_")
    if rng.random() < .05:
        src += "int cst_20;\n"
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"constant_store_early_local.variants": variants}
