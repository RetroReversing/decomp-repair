"""Generators for u64_pair_libcall: m2c's 32-bit halves and the divide helper call for a 64-bit global."""


def source(rng):
    hi, lo = rng.choice([("D_hi", "D_lo"), ("hi", "lo")])
    r = rng.choice(["temp_ret", "ret"])
    a1 = rng.choice(["temp_a1", "t1"])
    k = rng.choice(["4", "0x10", "1000", "010", "7"])
    m = rng.choice(["3", "0x3", "5"])
    cast = rng.choice(["", "(u32) "])
    style = rng.choice(["inline", "inline", "temp", "temp_line", "none"])
    first = f"(({hi} * 2) | ((u32) {lo} >> 0x1F)) + {hi} + ({a1} < (u32) {lo})"
    pre, low = "", f"{cast}{lo} * {m}"
    if style == "temp":
        low = a1
        first = first.replace(f"({a1} <", f"(({a1} = {cast}{lo} * {m}) <") if rng.random() < .5 else first.replace(f"({a1} <", f"({a1} <")
        first = f"(({a1} = {lo} * {m}) , {hi})" if rng.random() < .3 else first
    elif style == "temp_line":
        low = a1
        pre = f"    {a1} = {lo} * {m};\n"
    elif style == "none":
        low = rng.choice(["x", "1"])
    funcs = rng.choice(["func_800A", "__udivdi3"])
    lowcast = rng.choice(["(u32) ", ""])
    body = (f"{pre}    {r} = {funcs}({first}, {low}, 0, {k});\n    {hi} = {r};\n    {lo} = {lowcast}(u64) {r};\n")
    decls = ""
    if rng.random() < .7:
        decls += f"    s32 {r};\n"
    if rng.random() < .7:
        decls += f"    u32 {a1};\n"
    head = ""
    if rng.random() < .8:
        head += f"extern {rng.choice(['s32', 'u32', 'int', 'M2C_UNK'])} {hi};\n"
    if rng.random() < .8:
        head += f"extern u32 {lo};\n"
    tail = rng.choice(["", f"    use({lo});\n", f"    use({r});\n", f"    use({a1});\n"])
    return f"{head}void f(void) {{\n{decls}{body}{tail}}}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["z"])]


FUNCTIONS = {"u64_pair_libcall.variants": args}
