"""Generators for second_field_read (tests/module_diff.py): a field read into a local, used by later statements after a
store to another field, with a listing that loads a field and copies the register."""


def args(rng):
    offs = [0x7C, 0x80, 0x64, 0x84]
    def f(o, ty="s32"):
        return f"M2C_FIELD({rng.choice(['arg0'] * 6 + ['arg1'])}, {ty} *, 0x{o:x})"
    base = "arg0"
    def F(o, ty="s32"):
        return f"M2C_FIELD({base}, {ty} *, 0x{o:x})"
    lines = [f"    temp_a = {F(0x7C)};", f"    temp_t = {F(0x80)};"]
    lines = lines if rng.random() < .8 else lines[::-1]
    if rng.random() < .1:
        lines.insert(0, "    temp_t = 0;")
    uses = [f"    {F(0x64)} = temp_t;", f"    {F(0x80)} = temp_t - 5;", "    x = temp_t;", "    y = temp_t + 1;", "    foo(temp_t);", "    temp_t = temp_t + 2;"]
    filler = [f"    {F(0x84, 's16')} = 2;", f"    {F(0x7E, 's16')} = 3;", "    q = 1;", f"    {F(0x80)} = 7;", "    bar();"]
    if rng.random() < .6:
        lines.append(f"    {F(0x7C)} = temp_a + 1;")
    for _ in range(rng.randint(0, 2)):
        lines.append(rng.choice(filler))
    lines.append(f"    {F(rng.choice([0x64, 0x84, 0x7C]))} = 0;")
    for _ in range(rng.randint(1, 5)):
        lines.append(rng.choice(uses if rng.random() < .75 else filler))
    if rng.random() < .1:
        lines.insert(2, "    if (x) {\n        temp_t = 1;\n    }")
    src = "void func_80012340(void *arg0, void *arg1) {\n    s32 temp_a;\n    s32 temp_t;\n    s32 x;\n    s32 y;\n\n" + "\n".join(lines) + "\n}\n"
    off = rng.choice(["0x80"] * 6 + ["0x7C", "0x84"])
    asm = ["lw $a1, 0x7C($a0)", f"lw $v0, {off}($a0)", rng.choice(["addu $v1, $v0, $zero", "move $v1, $v0", "nop", "or $v1, $zero, $v0", "mov.s $f2, $v0"]),
           "addiu $v0, $v0, -0x5", "jr $ra", "sw $v0, 0x80($a0)"]
    if rng.random() < .15:
        asm.insert(2, "addiu $v0, $v0, 1")
    listing = "glabel func_80012340\n" + "\n".join("    /* 0 */  " + a for a in asm) + "\nendlabel func_80012340\n"
    if rng.random() < .05:
        listing = ""
    return [src, rng.choice(["func_80012340"] * 19 + ["nope"]), rng.choice(["", "s32 temp_t_2;\n"]), rng.choice(["mips"] * 19 + ["arm"]), listing]


FUNCTIONS = {"second_field_read.variants": args}
