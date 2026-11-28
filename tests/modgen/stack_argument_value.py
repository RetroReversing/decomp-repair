"""Generators for stack_argument_value: a call m2c cut at four arguments with the fifth/sixth in `spNN` locals, and the target's `sw .., 0x10($sp)` blocks."""
NAME = "func_80001234"
VALUES = ["0.0f", "-p->z * 0.2f", "1", "0x10", "arg1 + 2", "-1.5f", "3U", "1e3f"]


def args(rng):
    callee = rng.choice(["g", "g", "h"])
    nargs = rng.choice([4, 4, 4, 5, 3])
    extra = rng.choice([1, 1, 2, 3])
    first = ["i", "p", "x", "y", "z"][:nargs]
    locals_ = [f"sp{(nargs + k) * 4:X}" for k in range(extra)]
    if rng.random() < .3:
        locals_[0] = f"sp{rng.choice([0x10, 0x14, 0x18]):X}"
    calls = []
    for _ in range(rng.randint(1, 2)):
        stmts = "".join(f"    {l} = {rng.choice(VALUES)};\n" for l in locals_ if rng.random() < .92)
        used = list(first)
        if rng.random() < .3 and used:
            used[rng.randrange(len(used))] = locals_[0]
        wrap = rng.choice([("", ""), ("    if (cond) {\n", "    }\n")])
        calls.append(wrap[0] + stmts + f"    {callee}({', '.join(used)});\n" + wrap[1])
    decls = "".join(f"    {rng.choice(['s32', 'f32', 'f32'])} {l};\n" for l in locals_ if rng.random() < .93)
    proto = rng.choice([f"M2C_UNK {callee}({', '.join(['s32', 'void *', 'f32', 'f32', 'f32'][:nargs])});\n", f"s32 {callee}({', '.join(['s32', 'void *', 'f32', 'f32', 'f32'][:nargs])});\n",
                        f"extern void {callee}(void);\n", ""])
    src = proto + f"void {NAME}(void *p, s32 i) {{\n{decls}\n{''.join(calls)}}}\n"
    asm = []
    for _ in range(len(calls) + rng.choice([0, 0, 1])):
        for k in range(extra + (rng.random() < .1)):
            if rng.random() < .93:
                asm.append(f"/* 10 */  {rng.choice(['sw', 'swc1', 'sw'])}  $t{k}, {rng.choice([hex((nargs + k) * 4), str((nargs + k) * 4)] if rng.random() < .99 else ['010'])}($sp)\n")
        if rng.random() < .15:
            asm.append(rng.choice(["  beqz $a0, 4\n", "  jal other\n", "  nop\n", "loop:\n", "  j 4\n"]))
        asm.append(f"/* 14 */  jal        {callee}\n/* 18 */  {rng.choice(['nop', 'swc1 $f4, 0x10($sp)', 'sw $a0, 0x14($sp)'])}\n")
    return [src, rng.choice([NAME] * 15 + ["zz"]), "".join(asm) if rng.random() < .97 else ""]


def offsets(rng):
    return [args(rng)[2]]


FUNCTIONS = {"stack_argument_value.variants": args, "stack_argument_value.stored_offsets": offsets}
