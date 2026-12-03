"""Generators for void_returned_local: a void draft whose target returns a local pointer copied into $v0."""
from . import common


def asm_text(rng):
    reg = rng.choice(["s0", "s0", "s0", "s1", "a0", "t0", "s2"])
    rows = ["glabel f", "addiu $sp, $sp, -0x20", "sw $s1, 0x14($sp)", "addu $s1, $a0, $zero", "sw $s0, 0x10($sp)"]
    if rng.random() < .8:
        rows += ["jal alloc", "nop", rng.choice([f"addu ${reg}, $v0, $zero", f"move ${reg}, $v0", f"or ${reg}, $v0, $zero"])]
    if rng.random() < .5:
        rows += ["jal setup", f"addu $a0, ${reg}, $zero"]
    rows += ["addiu $v0, $zero, 0x1021", f"sw $v0, 0x0(${reg})", "lw $v1, 0x70($s1)"]
    last = rng.random()
    if last < .8:
        rows.append(rng.choice([f"addu $v0, ${reg}, $zero", f"move $v0, ${reg}", f"or $v0, $zero, ${reg}"]))
    elif last < .9:
        rows.append("lw $v0, 4($s1)")
    rows += ["sw $v1, 0x70($v0)", "lw $s0, 0x10($sp)", "jr $ra", "addiu $sp, $sp, 0x20", "endlabel f"]
    return "\n".join(rows) + "\n"


def source_text(rng, name):
    head_ret = rng.choice(["void", "void", "void", "void", "static void", "s32", "void *"])
    params = rng.choice(["void *arg0", "void *arg0", "s32 arg0, void *arg1", "void", ""])
    lines = [f"{head_ret} {name}({params}) {{"]
    loc = rng.choice(["temp_s0", "temp_v0", "var_s0", "obj"])
    kind = rng.choice(["void *", "void *", "struct T *", "s32", "u8 *"])
    lines.append(f"    {kind}{'' if kind.endswith('*') else ' '}{loc};")
    if rng.random() < .2:
        lines.append("    s32 other;")
    if rng.random() < .15:
        lines.append(f"    void *spare[2];")
    if rng.random() < .25:
        lines.append(f"    if (arg0 == 0) {{\n        return;\n    }}")
    lines.append(f"    {loc} = {rng.choice(['alloc(arg0 + 0x3C, 0)', '(void *) alloc(1)', 'arg0', 'g()', '0'])};")
    if rng.random() < .5:
        lines.append(f"    setup({loc});")
    if rng.random() < .3:
        lines.append("    if (arg0 == 1) {\n        return;\n    }")
    stores = [f"    {loc}->x = 0x1021;", f"    *(s32 *) {loc} = 3;", f"    M2C_FIELD({loc}, s32 *, 0x70) = 1;"]
    if rng.random() < .3:
        stores = [f"    do {{ {s.strip()} }} while (0);" for s in stores]
    lines += rng.sample(stores, rng.randint(1, 3))
    if rng.random() < .3:
        lines.append("    return;")
    if rng.random() < .1:
        lines.append(f"    return {loc};")
    lines.append("}")
    text = "\n".join(lines) + "\n"
    if rng.random() < .3:
        text = f"void {name}({params});\n" + text
    if rng.random() < .2:
        text = text.replace("temp_s0", rng.choice(["temp_s1", "var_a0"]))
    return text


def args(rng):
    name = "f" if rng.random() < .93 else "g"
    header = rng.choice(["", "", "", "void f(void);\n", "s32 f(void);\n"])
    asm = asm_text(rng) if rng.random() < .96 else ""
    return [source_text(rng, "f"), name, asm, header]


FUNCTIONS = {"void_returned_local.variants": args}
