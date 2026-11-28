"""Generators for unaligned_tail_struct_copy (tests/module_diff.py)."""

NAMES = ["load", "func_80013000", "copy_rec"]


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    first_ty = rng.choice(["M2C_UNK", "M2C_UNK32", "u8", "s8", "s32"])
    tail_ty = rng.choice(["s8", "u8", "M2C_UNK8", "s16", "u16", "M2C_UNK16"])
    tail_w = 1 if "8" in tail_ty else 2
    via0 = rng.choice(["08", "28"])
    base = int(via0, 16)
    via1 = f"{base + 4:02X}"
    via2 = f"{base + 4 + tail_w:02X}"
    use_temp = rng.random() < 0.55
    temp_decl = "    M2C_UNK temp_a3;\n" if use_temp else ""
    off0 = rng.choice(["0", "0x0", "0", "010" if rng.random() < 0.03 else "0"])
    if rng.random() < 0.02:
        off0 = "\u0660\u0661"
    if use_temp:
        head = (
            f"    temp_a3 = M2C_UNALIGNED32(M2C_FIELD(&D_80001000, M2C_UNK *, {off0}));\n"
            f"    sp{via0} = temp_a3;\n"
        )
    else:
        head = f"    sp{via0} = (s32) M2C_UNALIGNED32(M2C_FIELD(&D_80001000, s32 *, {off0}));\n"
    tail1 = f"    sp{via1} = M2C_FIELD(&D_80001000, {tail_ty} *, 4);\n"
    tail2 = f"    sp{via2} = M2C_FIELD(&D_80001000, s8 *, {4 + tail_w});\n" if tail_w == 1 and rng.random() < 0.6 else ""
    if rng.random() < 0.1:
        tail1 = ""
        tail2 = ""
    temp_use = rng.choice(["", " temp_a3", " temp_a3 = 1;"]) if use_temp else ""
    use_stmt = rng.choice([
        f"    take(*(&sp{via0} + index));\n",
        f"    take(&sp{via0});\n",
        f"    take(sp{via0});\n",
        f"    take(sp{via1});\n",
    ])
    if temp_use == " temp_a3":
        use_stmt = f"    take(*(&sp{via0} + index), temp_a3);\n"
    elif temp_use == " temp_a3 = 1;":
        use_stmt += "    temp_a3 = 1;\n    take(temp_a3);\n"
    pre_td = "typedef struct { char data[6]; } __repair_bytes6;\n" if rng.random() < 0.1 else ""
    huge_slot = "    u8 spFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF;\n" if rng.random() < 0.02 else ""
    src = (
        f"extern M2C_UNK D_80001000;\n{pre_td}"
        f"void {fn}(s32 index) {{\n"
        f"    {first_ty} sp{via0};\n    {tail_ty} sp{via1};\n    s8 sp{via2};\n{temp_decl}{huge_slot}\n"
        f"{head}{tail1}{tail2}{use_stmt}}}\n"
    )
    return [src, name]


FUNCTIONS = {"unaligned_tail_struct_copy.variants": args}
