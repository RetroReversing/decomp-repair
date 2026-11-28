"""Generators for measured_kmc_call_counter (tests/module_diff.py): a counter set before a guarded call, with the diff rows that move it."""


def variants(rng):
    counter = rng.choice(["i", "count", "idx"])
    call = rng.choice(["check", "func_80001000"])
    base = rng.choice(["D_80001000", "gBase"])
    decl = rng.choice([f"s32 {counter};"] * 9 + [f"u32 {counter};"])
    mid = rng.choice(["x = 1;", f"{counter} = 0;", f"use({counter});", "y();"])
    use_after = rng.choice([True] + [False] * 6)
    vol = rng.random() < .08
    amp = rng.random() < .08
    body = f"    {decl}\n    {rng.choice(['', 'volatile s32 v;'] if vol else [''])}\n    {counter} = 0;\n"
    body += rng.choice(["", "    /* c */\n"])
    body += f"    if ({call}((char *)&{base} + {rng.choice(['0x10', '16', '4u'])}) != 0) {{\n        {mid}\n    }}\n"
    if use_after:
        body += f"    work({counter});\n"
    if amp:
        body += f"    take(&{counter});\n"
    src = f"void fn(void)\n{{\n{body}}}\n"
    if rng.random() < .1:
        src = src.replace("    s32", "    s16")
    call_t = rng.choice([call] * 9 + ["other"])
    left = ["lui $a0, %hi(D)", f"jal {call_t}", f"addiu $a0, $a0, %lo({base})", "beqz $v0, 12", "move $s1, $zero"]
    rng.shuffle(left) if rng.random() < .05 else None
    rows = [[" ", l, l] for l in left]
    rows[-1] = ["r", "move $s1, $zero", "nop"] if rng.random() < .9 else ["r", "move $s2, $zero", "nop"]
    if rng.random() < .1:
        rows[-1] = ["r", "move $s1, $zero", "move $s1, $zero"]
    while len(rows) < rng.choice([24, 25, 26, 27, 28, 29, 30, 27, 27]):
        rows.insert(0, [" ", rng.choice(["nop", "addiu $sp, $sp, -0x20", "lw $v0, 0x10($sp)", "sw $a0, 0x18($sp)"]), ""])
        rows[0][2] = rows[0][1]
    for r in rows:
        if r[2] == "":
            r[2] = r[1]
    if rng.random() < .1:
        rows[1][1] = ""
    return [src, "fn" if rng.random() < .95 else "nope", rng.choice(["", "x"]), [tuple(r) for r in rows]]


FUNCTIONS = {"measured_kmc_call_counter.variants": variants}
