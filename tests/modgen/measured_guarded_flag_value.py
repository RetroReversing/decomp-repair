"""Generators for measured_guarded_flag_value (tests/module_diff.py): the delayed flag assignment shape, varied."""
NAMES = ["func_80001000", "f"]


def variants(rng):
    name = rng.choice(NAMES)
    off, test, mask = rng.choice([("1", "6", "2"), ("4", "3", "8"), ("1", "6", "2")])
    sym = rng.choice(["D_80001000", "gFlags"])
    dst, src = rng.choice([("var_a1", "arg0"), ("flag", "val")])
    s_off = off if rng.random() < .93 else "9"
    s_test = test if rng.random() < .95 else "7"
    s_mask = rng.choice([mask, hex(int(mask)), mask + "U"]) if rng.random() < .95 else "99"
    decl = f"extern M2C_UNK {sym};\n" if rng.random() < .95 else ""
    s32 = lambda n: f"  s32 {n};\n" if rng.random() < .96 else ""
    ind = rng.choice(["  ", "  ", "    "])
    assign = f"{dst} = {src} | {s_mask};"
    if rng.random() < .04:
        assign = f"{dst} = {dst} | {s_mask};"
    use = rng.choice([f"*(&{sym}) = {dst};", f"x = {dst};", f"y = 1;", "y = 1;"])
    after = rng.choice(["", "", "", "", "", f"  z = {dst};\n", f"  p = &{dst};\n"])
    mid = rng.choice(["", "", "", "", " /* c */"])
    source = (f"{decl}void {name}(s32 {src})\n{{\n{s32(src)}{s32(dst)}{ind}{assign}{mid}\n"
              f"{ind}if (M2C_FIELD(&{sym}, u8 *, -{s_off}) != {s_test}) {{\n{ind}{ind}{use}\n{ind}}}\n{after}}}\n")
    if rng.random() < .05:
        source = source.replace(f"{ind}{assign}", f"  x = 0; {assign}")
    header = rng.choice(["", "", f"#define {dst} 1\n"]) if rng.random() < .1 else ""
    blob = [[" ", "nop", "nop"] for _ in range(rng.randint(12, 36))]
    tgt = [f"lbu $v1, -{off}($a1)", f"addiu $v0, $zero, {test}", "beq $v1, $v0, .L1", f"ori $v1, $a0, {mask}", "sw $v1, ($a1)",
           f"lui $a2, %hi({sym})"]
    if rng.random() < .05:
        tgt[1] = f"addiu $v0, $zero, 0x{int(test):x}"
    cand = [f"ori $a1, $v0, {mask}", f"lbu $v1, -{off}($a0)"]
    k = rng.randint(0, len(blob))
    blob[k:k] = [["r", t, "nop"] for t in tgt]
    k = rng.randint(0, len(blob))
    blob[k:k] = [["r", "nop", c] for c in (cand if rng.random() < .95 else cand[:1])]
    if rng.random() < .05:
        blob = blob[:15]
    return [source, name if rng.random() < .97 else "zz", header, blob]


FUNCTIONS = {"measured_guarded_flag_value.variants": variants}
