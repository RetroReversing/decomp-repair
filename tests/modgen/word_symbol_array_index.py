"""Generators for word_symbol_array_index (tests/module_diff.py)."""

NAMES = ["update", "func_80011000", "tbl_fn"]


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    ty_a = rng.choice(["M2C_UNK", "s32", "u32", "int"])
    ty_b = rng.choice(["M2C_UNK", "s32"])
    decls = [f"extern {ty_a} D_A;", f"extern {ty_b} D_B;", "extern M2C_UNK D_C;"]
    mul = rng.choice(["i * 4", "i * 0x4", "i << 2"])
    cast = rng.choice(["", "*(s8 **)", "*(u8 *)", "*"])
    nested = f"*(((t * 4) + &D_B) * 4 + &D_A)" if rng.random() < 0.4 else f"*((t * 4) + &D_B)"
    temp_stmt = "    t = i * 4;\n" if rng.random() < 0.5 else "    t = i + 1;\n"
    disq = rng.choice(["", "", "    use(&D_A);\n", "    x = (u8 *)&D_A;\n"])
    src = (
        "\n".join(decls) + f"\nvoid {fn}(s32 i) {{\n    s32 t;\n{temp_stmt}"
        f"    v = {cast}(({mul}) + &D_A);\n"
        f"    w = {nested};\n"
        f"    use((i * 4) + &D_A);\n"
        f"    report((i * 0x32) + &D_C);\n"
        f"{disq}}}\n"
    )
    r = rng.random()
    if r < 0.3:
        return [src, name]
    if r < 0.5:
        return [src, name, None]
    return [src, name, "/* hdr */"]


FUNCTIONS = {"word_symbol_array_index.variants": args}
