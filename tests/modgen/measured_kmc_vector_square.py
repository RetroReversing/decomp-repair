"""Generators for measured_kmc_vector_square (tests/module_diff.py): the squared-vector asm rows (20 diff rows) and a draft with three locals."""

TARGET = ["lw $v0, ($a0)", "mult $v0, $v0", "mflo $v0", "sw $v0, ($a1)", "nop", "lw $v0, 4($a0)", "mult $v0, $v0", "mflo $v0",
          "sw $v0, 4($a1)", "nop", "lw $v0, 8($a0)", "mult $v0, $v0", "mflo $v0", "nop", "nop", "jr $ra", "sw $v0, 8($a1)"]


def variants(rng):
    left = list(TARGET)
    if rng.random() < .06:
        left[rng.randrange(len(left))] = "nop"
    rows = [[" ", l, l] for l in left]
    for i in (5, 10):
        if rng.random() < .94:
            rows[i] = ["r", left[i], ""]
    rows.append(["r", "", "nop"] if rng.random() < .94 else [" ", "", ""])
    while len(rows) < 20:
        rows.append(["r", "", rng.choice(["nop", "sw $v0, 4($a1)"])])
    if rng.random() < .05:
        rows.pop()
    src_, dst_ = rng.choice([("src", "dst"), ("a", "b"), ("a", "a")])
    n = rng.choice([("f", "s", "t"), ("a1", "a2", "a3"), ("f", "f", "t")])
    body = (f"    s32 {n[0]}; s32 {n[1]}; s32 {n[2]};\n    {n[0]} = M2C_FIELD({src_}, s32 *, 0);\n"
            f"    M2C_FIELD({dst_}, s32 *, 0) = (s32) ({n[0]} * {n[0]});\n    {n[1]} = M2C_FIELD({src_}, s32 *, 4);\n"
            f"    M2C_FIELD({dst_}, s32 *, 4) = (s32) ({n[1]} * {n[1]});\n    {n[2]} = M2C_FIELD({src_}, s32 *, 8);\n"
            f"    M2C_FIELD({dst_}, s32 *, 8) = (s32) ({n[2]} * {n[2]});\n")
    if rng.random() < .06:
        body = body.replace("* ", "+ ", 1)
    vol = rng.choice([""] * 9 + ["    volatile int z;\n"])
    sig = f"void fn(void *{src_}, void *{dst_})" if rng.random() < .94 else f"void fn(void *{dst_}, void *{src_})"
    src = f"{sig}\n{{\n{vol}{body}}}\n"
    return [src, "fn" if rng.random() < .96 else "nope", "", [tuple(r) for r in rows]]


FUNCTIONS = {"measured_kmc_vector_square.variants": variants}
