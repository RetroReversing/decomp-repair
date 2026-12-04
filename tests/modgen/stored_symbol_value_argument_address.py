"""Generators for stored_symbol_value_argument_address (tests/module_diff.py): an extern scalar stored with a literal, then passed as `SYM + K`."""

SYMS = ["D_800BBBA8", "D_80012340", "gFlag", "buf_x"]


def args(rng):
    syms = rng.sample(SYMS, 3)
    externs = "".join(f"extern {rng.choice(['s8', 'u8', 'const s32', 'int', 'unsigned char'])} {s};\n" for s in syms[:2])
    if rng.random() < .3:
        externs += f"extern s8 {syms[2]}[4];\n"
    stores = ["{s} = 0;", "{s} = 0x10;", "{s} = -1;", "{s} = - 2;", "{s} = x;", "{s} += 1;", "other = 3;", "{s} == 0;"]
    calls = ["f({s} + 1, 2);", "f(a, {s} - 4, b);", "g({s} + 0x10);", "if (g({s} + 2)) { h(); }", "sizeof({s} + 1);", "M2C_CALL({s} + 1);",
             "g(x + 1, {s}+1);", "while (f({s} + 3)) {}", "f(({s}) + 1);", "f({s} + y);", "f({s} * 2 + 1);", "z = g({s} - 7, 1);"]
    lines = []
    for _ in range(rng.randint(1, 4)):
        s = rng.choice(syms)
        if rng.random() < .7:  # a store of the symbol, then calls that pass it (the repair's real shape)
            lines.append("    " + rng.choice(stores[:3] + stores[3:5]).replace("{s}", s))
            if rng.random() < .3:
                lines.append("    " + rng.choice(stores).replace("{s}", rng.choice(syms)))
            lines.append("    " + rng.choice(calls).replace("{s}", s))
        else:
            lines.append("    " + rng.choice(stores + calls * 2).replace("{s}", s))
    if rng.random() < .1:
        lines.insert(0, "    volatile int v;")
    if rng.random() < .05:
        lines.insert(0, "#define Q 1")
    src = externs + f"void f_main(s32 x, s32 a, s32 b) {{\n    s32 y;\n" + "\n".join(lines) + "\n}\n"
    return [src, rng.choice(["f_main"] * 19 + ["nope"])]


FUNCTIONS = {"stored_symbol_value_argument_address.variants": args}
