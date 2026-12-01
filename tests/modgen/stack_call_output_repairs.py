"""Generators for stack_call_output_repairs (tests/module_diff.py): two calls filling a float stack buffer, one accumulator
subtracted after each, with the assembly rows (`[r, text, extra]`) that show the same register saved after both calls."""

ASM = ["jal sample", "addiu $a0, $sp, 0x20", "lwc1 $f0, 0x24($sp)", "mtc1 $fp, $f16", "sub.s $f16, $f16, $f0", "mfc1 $fp, $f16", "jal note", "nop",
       "jal sample", "addiu $a0, $sp, 0x20", "lwc1 $f2, 0x24($sp)", "mtc1 $fp, $f16", "sub.s $f16, $f16, $f2", "mfc1 $fp, $f16"]


def rows(rng):
    asm = list(ASM)
    for _ in range(rng.choice([0] * 12 + [1, 1, 2])):
        k = rng.randrange(len(asm))
        asm[k] = rng.choice([asm[k].replace("0x24", "0x28"), asm[k].replace("$fp", "$s7"), asm[k].replace("$f16", "$f18"), asm[k].replace("0x20", "0x30"), "nop",
                             "b out", asm[k] + " # c", "jal other", asm[k].replace("$f2", "$f0"), "addiu $a0, $sp, 0x20", "lwc1 $f0, 0x24($sp)",
                             "mtc1 $zero, $f0", "add.s $f0, $f0, $f0", "bne $a0, $zero, out"])
    if rng.random() < .03:
        asm = asm[:rng.randrange(len(asm))]
    if rng.random() < .05:
        asm = []
    return [[rng.choice(["r", "r", "s"]), a + rng.choice(["", "", "", "; x"]), ""] for a in asm]


def args(rng):
    reg = rng.choice(["fp"] * 30 + ["s7", "s0"])
    value = f"var_{reg}"
    typ = rng.choice(["f32"] * 8 + ["float", "double"])
    idx = rng.choice(["1"] * 12 + ["0x1", "2", "3", "0"])
    size = rng.choice(["3"] * 12 + ["2", "4"])
    first = rng.choice(["    sample(buffer, 1);"] * 25 + ["    sample(buffer);", "    if (c) sample(buffer, 1);", "    other(buffer, 1);", "    sample(&buffer, 1);"])
    note = rng.choice(["    note();"] * 20 + ["    note(var_fp);", "    if (bad) return;", "    L1:", "    return;", "    share(&var_fp);", ""])
    second = rng.choice(["    sample(buffer, 2);"] * 25 + ["    if (ready) sample(buffer, 2);", "    sample(buffer, 2)", "    other(buffer, 2);"])
    seed = rng.choice(["0.0f"] * 20 + ["0.0F", "1.0f"])
    stmt = f"    {value} = ({seed} - buffer[{idx}]) - buffer[{idx}];"
    if rng.random() < .04:
        stmt = stmt.replace(f"buffer[{idx}];", "buffer[0];", 1)
    decl_buf = rng.choice([f"    {typ} buffer[{size}];"] * 20 + [f"    {typ} buffer[{size}];\n    {typ} buffer[2];", f"    s32 buffer[{size}];"])
    decl_val = rng.choice([f"    {typ} {value};"] * 20 + [f"    {typ} {value};\n    {typ} {value};", ""])
    emit = rng.choice(["    emit(var_fp);"] * 3 + [f"    emit({value});", f"    emit(&{value});"])
    src = f"void f(void) {{\n{decl_buf}\n{decl_val}\n{first}\n{note}\n{second}\n{stmt}\n{emit}\n}}\n"
    if rng.random() < .03:
        src = src.replace("sample", "sample2")
    if rng.random() < .5:
        src = src.rstrip("\n")
    return [src, rng.choice(["f"] * 25 + ["z"]), rows(rng)]


FUNCTIONS = {"stack_call_output_repairs.variants": args}
