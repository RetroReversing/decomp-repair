"""Generators for masked_copy_counter_merge (tests/module_diff.py): word counter plus masked copy (count up, count down)."""


def up(rng):
    w, c = "var_a0", rng.choice(["var_v0", "var_a0", "var_v1"])
    mask = rng.choice(["0xFF", "0xff", "255", "0xFFFF", "65535", "0xF", "0xFfFf", "256"])
    n = rng.choice(["0", "0", "1", "010", "0x0"])
    n2 = rng.choice([n, n, "1", "0 & 0xFF"])
    inc = rng.choice([f"{w} += 1;", f"{w}++;", f"{w} += 2;"])
    sep = rng.choice(["\n        ", " ", "\n"])
    wdecl = rng.choice([f"    s32 {w};\n", f"    u32 {w};\n", f"    u8 {w};\n", ""])
    cdecl = rng.choice([f"    s32 {c};\n", f"    u8 {c};\n", f"    int {c};\n"])
    use = rng.choice([f"        foo({c});\n", f"        foo({c});\n        bar({w});\n", "        foo(1);\n", f"        foo({c});\n"])
    extra = rng.choice(["", f"    {c} = {n2} & 0xFF;\n"])
    return (wdecl + cdecl, f"    {w} = {n};\n    {c} = {n2} & 0xFF;\n    do {{\n{use}        {inc}{sep}{c} = {w} & {mask};\n    }} while ({c} != 4);\n")


def down(rng):
    c, w = rng.choice(["var_v0", "var_v1"]), rng.choice(["var_s0", "var_s1"])
    mask = rng.choice(["0xFFFF", "0xFFFF", "0xFF", "65535", "255", "0xF", ""])
    n = rng.choice(["9", "9", "5", "010"])
    n2 = rng.choice([n, n, "4"])
    reads = rng.choice([f"        a = {c} * 4;\n        t[{c}] = t[{c} - 1];\n", f"        t[{c}] = 1;\n", f"        a = {w} + 1;\n", f"        break;\n"])
    step = rng.choice([f"        {w} -= 1;\n", f"        {w}--;\n", f"        {w} -= 2;\n"])
    cp = f"{c} = {w}" + (f" & {mask}" if mask else "") + ";"
    test = rng.choice([f"i < ({w} & {mask or '0xFFFF'})", f"i < {w}", f"({w} & 0xFF) != 0"])
    wdecl = rng.choice([f"    s32 {w};\n", f"    u16 {w};\n", f"    u8 {w};\n", f"    u32 {w};\n"])
    cdecl = f"    s32 {c};\n"
    mid = rng.choice(["", "        foo(1);\n"])
    init = f"    {w} = {n};\n    {c} = {n2}" + (f" & {mask or '0xFFFF'}" if rng.random() < .8 else "") + ";\n"
    return (wdecl + cdecl, init + f"    do {{\n{reads}{mid}{step}        {cp}\n    }} while ({test});\n")


def args(rng):
    d1, b1 = (up if rng.random() < .5 else down)(rng)
    decls, body = d1, b1
    if rng.random() < .15:
        d2, b2 = (up if rng.random() < .5 else down)(rng)
        decls, body = d1 + d2, b1 + b2
    ret = rng.choice(["", "    return 0;\n", "    foo(var_v0);\n"])
    goto = "    goto out;\n" if rng.random() < .04 else ""
    src = f"s32 f(void) {{\n{decls}    s32 i;\n    s32 a;\n{goto}{body}{ret}}}\n"
    return [src, rng.choice(["f"] * 15 + ["nope"])]


FUNCTIONS = {"masked_copy_counter_merge.variants": args}
