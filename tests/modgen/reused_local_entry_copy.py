"""Generators for reused_local_entry_copy: m2c-style functions with scalar parameters read early, a reused local assigned later."""


def args(rng):
    name = rng.choice(["func_80001000", "f"])
    n = rng.randint(1, 4)
    kinds = ["s32", "u32", "s32", "u8", "s16", "s32", "u32", "u16", "void *", "f32"]
    params = [(f"arg{i}", rng.choice(kinds)) for i in range(n)]
    sig = ", ".join(f"{t} {p}" for p, t in params)
    locs = [("temp_s0", rng.choice([params[0][1]] * 4 + ["s32", "u32", "u8"])), ("temp_s1", rng.choice(["s32", "u32"]))]
    decls = "".join(f"    {t} {v};\n" for v, t in locs if rng.random() < .9)
    if rng.random() < .15:
        decls += "    s32 x = 1;\n"
    P = lambda: rng.choice([p for p, _ in params])
    early = []
    for _ in range(rng.randint(1, 3)):
        early.append(rng.choice([f"    g({P()} & 0xFF);", f"    h({P()} & 0xFFFF);", f"    x = {P()} + 1;", f"    g({P()});", f"    g({P()});", f"    {P()} = 0;" if rng.random() < .2 else f"    h({P()} & 3);",
                                 "    temp_s0 = 1;" if rng.random() < .05 else "    k();", "    k();", "    k();", "    if (a) { b(); }"]))
    late = [rng.choice(["    temp_s0 = temp_s1 * 0x10;", "    temp_s0 = 3;", "    temp_s0 = arg0;"]),
            rng.choice([f"    g({P()} | 0x7000);", f"    return {P()};", f"    h({P()}, temp_s0);", "    k();"])]
    body = "\n".join(early + late) + "\n"
    if rng.random() < .15:
        body = f"    do {{\n{body}    }} while (0);\n"
    pre = rng.choice(["", "", "", "    asm(\"nop\");\n"] if rng.random() < .1 else [""])
    src = f"void {name}({sig}) {{\n{decls}{pre}{body}}}\n"
    if rng.random() < .05:
        src = src.replace("arg0", "arg0_in", 1)
    if rng.random() < .05:
        src = src.replace("temp_s0 = temp_s1", "p = &arg0;\n    temp_s0 = temp_s1", 1)
    return [src, name if rng.random() < .95 else "other"]


FUNCTIONS = {"reused_local_entry_copy.variants": args}
