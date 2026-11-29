"""Generators for masked_counter_repairs: m2c's masked byte counter loops (guarded and unguarded) and `s8` byte parameters."""
LIMITS = ["(u8) M2C_FIELD(arg0, u8 *, 0x19)", "(u8) arg1", "0x1E", "N"]
BODIES = ["        func_80001000(var_v0);", "        D_80002000[var_v0] = 1;", "        sp10 = var_s1 + var_v0;", "        x = var_v0;"]


def loop(rng, unguarded):
    mask = rng.choice(["0xFF", "0xFF", "0xff", "255", "0xFFFF", "65535"])
    copy = rng.random() < .8
    lim = rng.choice(LIMITS)
    if unguarded:
        lim = rng.choice(["0x1E", "30", "0x1E", "5", "9", "010" if rng.random() < .05 else "7"])
    body = "\n".join(rng.choice(BODIES) for _ in range(rng.randint(1, 2)))
    step = f"        var_s1 += 1;\n" if rng.random() < .85 else "        var_s1++;\n"
    if copy:
        step += f"        var_v0 = var_s1 & {mask};\n"
    cast = rng.choice(["(u32) ", "(u32) ", ""])
    cond = f"{cast}(var_s1 & {mask}) < {lim}"
    if unguarded:
        k = rng.choice(["0", "1", "2", "9", "40", "0", "1", "01" if rng.random() < .05 else "3"])
        setup = f"    var_s1 = {k};\n" + (f"    var_v0 = {k} & {mask};\n" if copy else "")
        return setup + f"    do {{\n{body}\n{step}    }} while ({cond});\n"
    left = rng.choice(["0", "0", "temp_a1", "arg1"])
    pre = "    var_s1 = 0;\n"
    if left != "0" and rng.random() < .8:
        pre = f"    if ({left} != 0) {{\n        return;\n    }}\n" + pre
    first = f"        var_v0 = 0 & {mask};\n" if copy and rng.random() < .85 else ""
    guard_lim = lim if rng.random() < .93 else "other"
    return pre + f"    if ({left} < {guard_lim}) {{\n{first}        do {{\n{body}\n{step}        }} while ({cond});\n    }}\n"


def source(rng, name, unguarded=None):
    params = rng.choice(["s32 arg0, s32 arg1", "s32 arg0, s8 arg1", "s32 arg0, s16 arg1", "s8 arg1", "s32 arg0, s8 arg1", "s32 arg0, s16 arg1"])
    decls = "".join(f"    {rng.choice(['s32', 'u32', 'int', 's16'])} {v};\n" for v in ["var_s1", "var_v0", "temp_a1"] if rng.random() < .93)
    out = []
    n = 1 if rng.random() < .8 else 2
    for _ in range(n):
        out.append(loop(rng, rng.random() < .35 if unguarded is None else unguarded))
    use = ""
    if "arg1" in params:
        use = rng.choice(["    D_1 = arg1 & 0xFF;\n", "    x = (arg1 & 0xFF);\n", "    M2C_FIELD(arg0, u8 *, 4) = arg1;\n", "    D_3 = (arg1 & 0xFFFF);\n", "    D_4 = arg1 & 0xFF;\n", "    return arg1 & 0xFFFF;\n", "    y = arg1 + 1;\n" if rng.random() < .15 else "    D_5 = arg1 & 0xFF;\n"])
        if rng.random() < .4:
            use += rng.choice(["    D_2 = arg1 & 0xFF;\n", "    z = arg1 & 0xFFFF;\n"])
    if rng.random() < .1:
        use += "    var_s1 = 3;\n"
    return f"void {name}({params}) {{\n{decls}{''.join(out)}{use}}}\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    return [source(rng, name), name if rng.random() < .95 else "h"]


def mk(unguarded):
    return lambda rng: [source(rng, "f", unguarded), "f"]


FUNCTIONS = {"masked_counter_repairs.variants": args, "masked_counter_repairs.byte_parameters": args,
             "masked_counter_repairs.counter_loops": mk(False), "masked_counter_repairs.unguarded_loops": mk(True)}
