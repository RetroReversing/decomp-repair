"""Generators for unknown_symbol_offset_repairs (tests/module_diff.py): `*(&D_800C0784 + temp)` on M2C_UNK symbols."""


def offset_expr(rng, temp):
    return rng.choice([f"{temp}", f"{temp}", "arg2 * 0x10", "(arg2 * 0x10)", "arg2 << 4", "arg2 * 6", "0x20", "0x21", "arg2->k * 8", "x + 4", "(arg2 << 3)", "i * 4", "a->b << 1", "i * 4"])


def args(rng):
    kinds = ["M2C_UNK", "M2C_UNK", "M2C_UNK32", "M2C_UNK16", "s32"]
    decls = []
    syms = rng.sample(["D_800C0784", "D_800C0800", "D_80000010"], rng.randint(1, 2))
    for s in syms:
        decls.append(f"extern {rng.choice(kinds)} {s};")
    temps = ["temp", "temp_v0"]
    body = []
    if rng.random() < .6:
        body.append(f"s32 {temps[0]};")
    if rng.random() < .5:
        body.append(rng.choice([f"{temps[0]} = arg2 * 0x10;", f"{temps[0]} = (arg2 << 4);", f"{temps[0]} = arg2 * 6;", f"{temps[0]} = f(arg2) * 8;", f"{temps[0]} = arg2 * 8;\n    {temps[0]} += 4;"]))
    for _ in range(rng.randint(1, 3)):
        s = rng.choice(syms)
        o = offset_expr(rng, temps[0])
        body.append(rng.choice([f"v = *(&{s} + {o});", f"f(&{s} + {o});", f"g(a, &{s} + 0x10);", f"v = &{s} + 0x20;", f"v = *(&{s} + {o}) + *(&{s} + {o});", f"*(&{s} + {o}) = 1;", f"h((&{s} + {o}), 2);", f"x = (&{s} + {temps[0]});"]))
    src = "\n".join(decls) + "\nvoid f(s32 arg2)\n{\n    " + "\n    ".join(body) + "\n}\n"
    if rng.random() < .02:
        src = src.replace("\n    ", " ")
    if rng.random() < .02:
        src = src.replace("0x10", "010", 1)
    if rng.random() < .05:
        src = src.replace("void f", "void g")
    return [src, rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"unknown_symbol_offset_repairs.variants": args}
