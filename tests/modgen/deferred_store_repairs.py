"""Generators for deferred_store_repairs: m2c matrix-times-vector runs of M2C_FIELD stores, with load temporaries."""


def args(rng):
    base = rng.choice(["arg2", "arg2", "out"])
    ty = rng.choice(["f32", "f32", "s32"])
    n = rng.choice([2, 3, 3, 3, 4])
    tmp = rng.random() < .75
    names = ["temp_ft2", "temp_ft1", "temp_ft0"]
    decl = "".join(f"    f32 {t};\n" for t in names if rng.random() < .93) if tmp else ""
    if tmp and rng.random() < .1:
        decl += "    f32 temp_ft2;\n"
    loads = "".join(f"    {t} = M2C_FIELD(arg1, f32 *, {i * 4});\n" for i, t in enumerate(names)) if tmp else ""
    ind = rng.choice(["    ", "    ", "  ", "\t"])
    stores = ""
    for i in range(n):
        use = names[i % 3] if tmp else "M2C_FIELD(arg1, f32 *, 0)"
        val = rng.choice([f"(f32) ((M2C_FIELD(arg0, f32 *, {i * 4}) * {use}) + (M2C_FIELD(arg0, f32 *, 12) * {use}))", f"M2C_FIELD(arg0, f32 *, {i * 4}) * {use}",
                          f"{use} + 1.0f", f"foo({use})", "3", f"(f32) bar(M2C_FIELD(arg0, f32 *, 0))"] if rng.random() < .25 else
                         [f"(f32) ((M2C_FIELD(arg0, f32 *, {i * 4}) * {use}) + (M2C_FIELD(arg0, f32 *, 12) * {use}))", f"M2C_FIELD(arg0, f32 *, {i * 4}) * {use}"])
        b = base if rng.random() < .93 else "arg3"
        off = rng.choice([f"{i * 4}", f"0x{i * 4:X}", f"{i * 4}"])
        gap = "" if rng.random() < .93 else "    x = 1;\n"
        stores += f"{ind}M2C_FIELD({b}, {ty} *, {off}) = {val};\n{gap}"
    tail = rng.choice(["", "    return;\n", "    w = 1;\n    M2C_FIELD(arg2, f32 *, 20) = 2.0f;\n"])
    src = f"void f(f32 *arg0, f32 *arg1, f32 *arg2) {{\n{decl}{loads}{stores}{tail}}}\n"
    return [src, "f" if rng.random() < .96 else "g"]


FUNCTIONS = {"deferred_store_repairs.variants": args}
