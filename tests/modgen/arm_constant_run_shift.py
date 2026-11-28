"""Generators for arm_constant_run_shift (tests/module_diff.py)."""

NAMES = ["billboard", "func_8000A000", "draw"]
VARS = ["x0", "y0", "z0", "r", "g", "b", "a", "u", "v"]
VALS = ["0", "1", "-1", "0xff", "0X10u", "42L", "1.5f", "-0.25", "1e-2f", "3.0F"]


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    k = rng.randint(3, 8)
    chosen = VARS[:k]
    decls = [f"    s16 {chosen[0]}, {chosen[1]};"]
    for v in chosen[2:]:
        qual = rng.choice(["", "", "", "volatile ", "static ", "extern "])
        ty = rng.choice(["s16", "u8", "f32", "s32"])
        decls.append(f"    {qual}{ty} {v};")
    if rng.random() < 0.15:
        decls.append(f"    take(&({chosen[0]}));")
    n_arms = rng.randint(2, 5)
    arms = []
    for arm_idx in range(n_arms):
        kw = "if (mode == 0)" if arm_idx == 0 else (f"else if (mode == {arm_idx})" if arm_idx < n_arms - 1 else "else")
        stmts = []
        for idx, v in enumerate(chosen):
            if arm_idx > 0 and idx == k - 1 and rng.random() < 0.35:
                continue
            stmts.append(f"        {v} = {rng.choice(VALS)};")
            if arm_idx == 1 and idx == 1 and rng.random() < 0.15:
                stmts.append("        helper();")
            if arm_idx == 2 and idx == 1 and rng.random() < 0.15:
                stmts.append(f"        {chosen[0]} = 9;")
        arms.append(f"    {kw} {{\n" + "\n".join(stmts) + "\n    }")
    extra = "    return 0;\n    goto done;\ndone:\n" if rng.random() < 0.15 else ""
    src = f"s32 {fn}(s32 mode) {{\n" + "\n".join(decls) + "\n" + "\n".join(arms) + f"\n{extra}}}\n"
    return [src, name]


FUNCTIONS = {"arm_constant_run_shift.variants": args}
