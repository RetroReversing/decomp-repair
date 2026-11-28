"""Generators for measured_guarded_zero (tests/module_diff.py): target/candidate listings where the target zeroes `$s1` after the guarded call and the
candidate before it, with source `x = 0; if (callee(..)) { ... x ... }` and the refusals (escaped, redeclared, used after, defined)."""
NAME = "func_80001234"


def variants(rng):
    callee = rng.choice(["foo", "bar_1", "func_80002000"])
    off = rng.choice([16, 0x10, 24, 0x18])
    br = rng.choice([8, 12, 0x14])
    tcall = rng.choice([callee] * 9 + ["other"])
    target = ["addiu $sp, $sp, -32", f"jal {tcall}", f"sw $s0, {off}($sp)", f"beqz $v0, {br}", "move $s1, $zero", "lw $ra, 20($sp)"]
    cand = ["addiu $sp, $sp, -32", "move $s1, $zero", f"jal {callee}", f"sw $s0, {off if rng.random() < .93 else off + 4}($sp)", f"beqz $v0, {br}", "nop", "move $s1, $zero", "lw $ra, 20($sp)"]
    if rng.random() < .08:
        cand = [c for c in cand if c != "move $s1, $zero"]
    if rng.random() < .05:
        cand[-2] = "move $s1, $zero  "
    n = max(len(target), len(cand))
    rows = [["i", target[i] if i < len(target) else "", cand[i] if i < len(cand) else ""] for i in range(n)]
    x = rng.choice(["x", "ok", "var_s1"])
    ty = rng.choice(["s32", "u32", "int", "s32", "u32", "s16"])
    decl = rng.choice([f"    {ty} {x};\n"] * 8 + ["", f"    {ty} {x};\n    {ty} {x};\n"])
    mid = rng.choice(["", "    foo2();\n", f"    {x}2 = 1;\n", "    // c\n"])
    zero = rng.choice([f"{x} = 0;"] * 8 + [f"{x}  =  0 ;", f"{x} = 1;"])
    gcallee = callee if rng.random() < .92 else "zz"
    cond = rng.choice([f"{gcallee}(a)"] * 4 + [f"{gcallee}(a, 2) != 0", f"{gcallee}({x})", f"!{gcallee}()", "q ? 1 : 2"])
    inner = rng.choice([f"{x} = 5;", f"use({x});", f"use({x});", f"{x}++;", "g();"])
    after = rng.choice(["", "", "", "", "", f"    use({x});\n", f"    p = &{x};\n"])
    post = rng.choice(["", f"    {x} = 9;\n"]) if rng.random() < .1 else ""
    gap = rng.choice(["\n    ", " ", "\n"])
    src = f"void {NAME}(void) {{\n{decl}{mid}    {zero}{gap}if ({cond}) {{\n        {inner}\n    }}\n{after}{post}}}\n"
    if rng.random() < .05:
        src = src.replace("{\n    " + ty, "{\n    volatile " + ty, 1)
    header = rng.choice([""] * 8 + [f"#define {x} 5\n"])
    return [src, NAME if rng.random() < .96 else "zz", header, rows]


FUNCTIONS = {"measured_guarded_zero.variants": variants}
