"""Generators for staged_constant_index: `t = K; X = t;` staging and `(&D)[i]` address-indexed scalar externs."""

def args(rng):
    t = rng.choice(["t", "tmp"])
    typ = rng.choice(["s32", "u32", "int", "unsigned int", "M2C_UNK", "s16", "long", "register s32"])
    k = rng.choice(["0x190", "400", "-1", "0", "0xFF", "010"])
    lines = [f"    {t} = {k};", f"    {rng.choice(['p->f', 'a[1]', '*q', 'x'])} = {t};"]
    arms = []
    use = rng.choice([f"    {t} = p->f;\n    y = {t};", f"    y = {t};", f"    {t} = 3;\n    y = {t} + 1;", f"    if (a) {{\n        {t} = 2;\n        y = {t};\n    }}", f"    y = {t};\n    {t} = 5;", f"    g(&{t});", ""])
    if rng.random() < .5:
        ordering = ["{\n" + "\n".join(lines) + "\n}", use]
        body = "\n".join(lines) + "\n" + use
    else:
        body = use + "\n" + "\n".join(lines)
    ext = ""
    uses = []
    for sym in rng.sample(["D_80001000", "D_X", "gTab"], rng.randint(0, 2)):
        et = rng.choice(["M2C_UNK", "s32", "s16", "u8", "f32", "float", "struct Foo"])
        ext += f"extern {et} {sym};\n"
        form = rng.choice([f"(&{sym})[i]", f"*(&{sym} + i)", f"{sym}", f"( & {sym} )[j]", f"*(&{sym} + 4)", f"(&{sym})[i + 1]"])
        uses.append(f"    z += {form};")
    decl = f"    {typ} {t};\n"
    src = f"{ext}s32 f(s32 i) {{\n{decl}{body}\n" + "\n".join(uses) + "\n    return 0;\n}\n"
    if rng.random() < .1:
        src = src.replace("    y =", "  lbl:\n    y =", 1)
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"staged_constant_index.variants": args}
