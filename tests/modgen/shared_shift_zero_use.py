"""Generators for shared_shift_zero_use: m2c's `((u32)((A * 8) + (v = T * 4))) + (R + v)` allocation-size sums and spoilers."""


def args(rng):
    A = rng.choice(["a", "arg0", "(x + 1)", "p->n"] * 5 + ["f(a)", "a = 1", ""])
    T = rng.choice(["t", "arg1", "p->m"] * 6 + ["t++"])
    R = rng.choice(["r", "0x10", "(r + 2)"] * 5 + ["g(r)", "r = 2"])
    v = rng.choice(["v", "temp_a0", "w"])
    op = rng.choice([f"{T} * 4", f"{T} * 8", f"{T} << 2", f"{T} * 4", f"{T} << 3", f"{T} * 3", f"{T} << 9", f"{T} * 2", f"{T}*256", f"{T}<<1"])
    cast = rng.choice(["(u32) ", "(s32) ", "(unsigned int)", "", "", "(char *) "])
    g1 = f"(({A} * 8) + ({v} = {op}))"
    cast = cast or "(u32) "
    expr = rng.choice([f"({cast}{g1}) + ({R} + {v})"] * 5 + [f"(({cast}{g1})) + ({R} + {v})", f"{g1} + ({R} + {v})", f"{g1} + ({R} + {v} + {v})",
                       f"{g1} + ({R} + w)", f"({cast}({A} * 8 + ({v} = {op}))) + ({R} + {v})"])
    if rng.random() < .1:
        expr = expr.replace(v + ")", v + " ", 1)
    src = f"s32 func_80001(void) {{\n    return {expr};\n}}\n"
    if rng.random() < .1:
        src = src.replace("return", "volatile s32 q;\n    return", 1)
    if rng.random() < .05:
        src = "#if 1\n" + src
    return [src, rng.choice(["func_80001"] * 9 + ["other"])]


FUNCTIONS = {"shared_shift_zero_use.variants": args}
