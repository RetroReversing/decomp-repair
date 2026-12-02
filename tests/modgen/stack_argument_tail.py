"""Generators for stack_argument_tail (tests/module_diff.py): a call short of the words the target stores at 0x10($sp) and above."""

REGS = ["$v0", "$v1", "$s0", "$t1", "$zero", "$a2"]


def asm_for(rng, callee, n_words):
    lines = ["addiu      $sp, $sp, -0x30", "sw         $ra, 0x28($sp)"]
    if rng.random() < .4:
        lines.append("sw         $s0, 0x30($sp)")
    for k in range(rng.randint(1, 3)):
        block = []
        if rng.random() < .4:
            block.append(rng.choice(["nop", f"beqz $a0, .L{k}", "jr $ra"]))
        for w in range(n_words if k == 0 else rng.randint(0, n_words)):
            reg = rng.choice(REGS[:5] if rng.random() < .85 else REGS)
            if reg in ("$v0", "$s0", "$t1") and rng.random() < .7:
                imm = rng.choice(["0x46", "5", "-3", "0x5", "12", "0", "08" if rng.random() < .03 else "7"])
                block.append(rng.choice([f"addiu      {reg}, $zero, {imm}", f"ori {reg}, $zero, {imm}", f"li {reg}, {imm}"]))
            if rng.random() < .1:
                block.append(f"lw {reg}, 0x20($sp)")
            off = hex(0x10 + 4 * w) if rng.random() < .9 else str(0x10 + 4 * w)
            block.append(f"sw         {reg}, {off}($sp)")
        if rng.random() < .9:
            block.append(f"jal        {callee}")
            block.append(rng.choice(["nop", "sw         $zero, 0x1C($sp)", "addu $a0, $zero, $zero"]))
        lines += block
    lines += ["lw         $ra, 0x28($sp)"] + (["lw $s0, 0x30($sp)"] if rng.random() < .4 else [])
    return "\n".join(lines) + ("\n" if rng.random() < .7 else "")


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    n = rng.randint(1, 4)
    have = rng.randint(2, 7)
    callee = "g"
    arg_list = ["a", "2", "3", "4", "5", "(float) 0", "0.0f", "0", "(double)0.0"]
    call_args = ", ".join(arg_list[:have] if rng.random() < .7 else [rng.choice(arg_list) for _ in range(have)])
    proto = rng.choice(["extern s32 g();\n", "s32 g(s32 *, s32, s32, s32);\n", "s32 g(void);\n", "s32 g(int a, ...);\n", ""])
    pad = rng.choice(["", "    volatile unsigned int pad;\n", "    volatile int pad;\n    volatile int q;\n"])
    use = "    q = pad;\n" if rng.random() < .1 else ""
    calls = "".join(f"    {rng.choice(['', 'x = '])}{callee}({call_args});\n" for _ in range(rng.randint(1, 2)))
    src = f"{proto}void {name}(s32 a) {{\n{pad}{use}{calls}}}\n"
    asm = asm_for(rng, callee, n) if rng.random() < .95 else ""
    return [src, name if rng.random() < .95 else "other", asm]


FUNCTIONS = {"stack_argument_tail.variants": args}
