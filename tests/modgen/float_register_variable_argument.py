"""Generators for float_register_variable_argument (tests/module_diff.py): integer variables and data words that travel as floats through $aN."""
import random

BITS = ["0x3F800000", "0x40000000", "0x3F000000", "1065353216", "0x41200000", "0x12345678", "010", "0"]


def asm_for(rng, callee, regs):
    lines = []
    for r in regs:
        lines.append(f"/* 1 */ lwc1 $f20, %lo(D_80001000)($at)")
        lines.append(f"/* 2 */ mfc1 $a{r}, $f20")
    if rng.random() < .1:
        lines.append("glabel L1")
    lines.append(f"/* 3 */ jal {callee}" if rng.random() < .97 else f"/* 3 */ jalr $t9")
    lines.append(rng.choice(["/* 4 */ nop", "/* 4 */ mfc1 $a3, $f20", "/* 4 */ addiu $a2, $zero, 1"]))
    if rng.random() < .2:
        lines.insert(rng.randint(0, len(lines)), rng.choice(["L0:", "/* 9 */ beqz $v0, .L1", "/* 9 */ j .L2", "/* 9 */ nop"]))
    return "\n".join(lines)


def args(rng):
    callee = rng.choice(["g", "func_80001000"])
    n = rng.choice([4, 4, 4, 3, 5])
    ptypes = ["u8 *"] + [rng.choice(["s32"] * 12 + ["int", "u32", "s32 x", "f32", "const s32 c"]) for _ in range(n - 1)]
    pos = rng.choice([[3]] * 12 + [[2], [1, 3], [3, 4], [9]])
    regs = [p for p in pos if p <= 3] or [3]
    reg3 = 3 in regs
    index = 3
    proto = f"void {callee}({', '.join(ptypes)});"
    sym = rng.choice(["D_80001000", "D_80001000", "D_80002000"])
    var = rng.choice(["temp_fs0", "temp_s0", "val"])
    ext = rng.choice([f"extern s32 {sym};"] * 12 + [f"extern u32 {sym};", f"extern int {sym};", f"extern f32 {sym};", f"extern s32 {sym};\nextern s32 {sym};", ""])
    decl = rng.choice([f"    s32 {var};\n"] * 12 + [f"    u32 {var};\n", f"    f32 {var};\n", ""])
    calls = []
    for k in range(rng.randint(1, 3)):
        kind = rng.random()
        if kind < .6:
            a = var
        elif kind < .68:
            a = f"(s32) {var}"
        elif kind < .88:
            a = rng.choice(BITS)
        elif kind < .9:
            a = sym
        else:
            a = rng.choice(["foo()", "(f32)x", "x + 1"])
        cargs = ["a", "1", "2", "3", "4"][:n]
        cargs[0] = rng.choice(["a", "b"])
        if index < n:
            cargs[index] = a
        if rng.random() < .02:
            cargs = cargs[:-1]
        calls.append(f"    {callee}({', '.join(cargs)});")
    pre = []
    if decl:
        pre.append(rng.choice([f"    {var} = {sym};"] * 8 + [f"    {var} = {rng.choice(BITS)};", f"    {var} = {sym};\n    {var} = other;", f"    {var} = x;"]))
    if rng.random() < .15:
        pre.append(f"    r = {var} + 1;")
    name = rng.choice(["f"] * 12 + [callee])
    src = f"{ext}\n{proto}\nvoid {name}(u8 *a, u8 *b)\n{{\n{decl}" + "\n".join(pre + calls) + "\n}\n"
    asm = asm_for(rng, callee, regs if reg3 else regs)
    if rng.random() < .05:
        asm = ""
    return [src, rng.choice(["f"] * 15 + ["nope"]), asm]


FUNCTIONS = {"float_register_variable_argument.variants": args}
