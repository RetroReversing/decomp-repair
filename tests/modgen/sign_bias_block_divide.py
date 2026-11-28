"""Generators for sign_bias_block_divide: m2c's `V = X; if (V < 0) { V += 2^k-1; }` with later `V >> k` uses (and near misses)."""
NAME = "func_80001234"


def variants(rng):
    ty = rng.choice(["s32"] * 5 + ["s16", "u32", "int", "signed char", "s8"])
    k = rng.choice([1, 4, 8, 8, 12, 16])
    c = (1 << k) - 1 if rng.random() < .93 else rng.choice([7, 0xFF, 3])
    cs = rng.choice([f"0x{c:X}", f"{c}", f"0x{c:x}U", f"{c}u"])
    load = rng.choice(["(*(s32 *)((s8 *)arg0 + 0))"] * 3 + ["arg0->a", "arg1[2]", "g + 1", "f(x)", "arg0 & 0xFF"] * 2 + ["a = b", "x++"])
    v = rng.choice(["var_a1", "var_v0"])
    braces = rng.random() < .6
    block = (f"    if ({v} < 0) {{\n        {v} += {cs};\n    }}\n" if braces else f"    if ({v} < 0)\n        {v} += {cs};\n")
    if rng.random() < .05:
        block = block.replace("< 0", "< 1")
    uses = []
    for _ in range(rng.randint(1, 4)):
        kk = k if rng.random() < .93 else k + 1
        kt = rng.choice([str(kk), hex(kk), f"{kk}U"])
        e = f"{v} >> {kt}"
        uses.append(rng.choice([f"    f(&G, {e}, 1);\n", f"    x = {e};\n", f"    return {e};\n", f"    y = ({e}) + 1;\n",
                                f"    y = {e} == 1;\n", f"    z = a ? {e} : 0;\n", f"    w = {e} < 3;\n"]))
        if rng.random() < .05:
            uses.append(f"    h({v});\n")
    other = f"    {rng.choice(['s32', 'u8'])} var_x;\n" if rng.random() < .2 else ""
    pre = rng.choice([";", "", " "])
    src = (f"void {NAME}(s32 *arg0) {{\n    {ty} {v};\n{other}    {v} = {load};\n" + block + "".join(uses) + "}\n")
    if rng.random() < .1:
        src = src.replace(f"    {v} = {load};\n", f"    t = 1;\n    {v} = {load};\n")
    return [src, NAME if rng.random() < .97 else "zz"]


FUNCTIONS = {"sign_bias_block_divide.variants": variants}
