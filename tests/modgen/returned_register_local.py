"""Generators for returned_register_local (tests/module_diff.py): a MIPS epilogue copying a saved register into $v0."""
from . import common

REGS = ["s0", "s1", "s2", "a0", "v1", "zero", "v0", "sp", "ra", "t0"]


def asm_text(rng, reg=None):
    reg = reg or rng.choice(REGS)
    rows = ["glabel func_80001234", "/* 000000 80001234 27BDFFE8 */ addiu $sp, $sp, -24", "    sw $s0, 16($sp)",
            "    move $s0, $a0", "    jal other", "    nop"]
    if rng.random() < .3:
        rows.insert(rng.randint(2, len(rows)), "    move $s2, $a0")
    if rng.random() < .15:
        rows.insert(rng.randint(2, len(rows)), "    addu $s1, $a1, $zero")
    k = rng.random()
    if k < .75:
        rows.append(f"    move $v0, ${reg}")
    elif k < .85:
        rows.append(f"    {rng.choice(['addu', 'or', 'daddu'])} $v0, {rng.choice(['$zero, $%s' % reg, '$%s, $zero' % reg, '$s0, $s1'])}")
    elif k < .9:
        rows.append("    lw $v0, 4($s0)")
    elif k < .95:
        rows.append("    li $v0, 1")
    else:
        rows.append(f"    sw $v0, 0($s0)")
    if rng.random() < .1:
        rows.append(rng.choice(["    beqz $s0, .L1", "    jal x", "    b .L2"]))
    rows += [".L1:", "    lw $s0, 16($sp)", "    jr $ra", rng.choice(["    addiu $sp, $sp, 24", "    nop"]), "endlabel func_80001234"]
    if rng.random() < .1:
        rows.insert(-1, "    jr $ra")
    if rng.random() < .05:
        rows = [r for r in rows if "jr $ra" not in r]
    if rng.random() < .1:
        rows.insert(rng.randint(0, len(rows)), "")
    return "\n".join(rows) + ("\n" if rng.random() < .5 else "")


def source_text(rng, reg):
    ret = rng.choice(["s32", "s32", "s32", "s32", "s32", "void *", "u8", "f32", "static s32", "struct T *", "u16"])
    use_params = rng.choice([["s32 arg0", "void *arg1"], ["void"], [], ["f32 arg0"], ["struct T *arg0"]])
    params = ", ".join(use_params)
    locs = [f"    s32 temp_{reg};", "    void *var_s0;", f"    struct T *var_{reg};", "    s32 arr[2];", "    s32 other;"]
    body = rng.sample(locs, rng.randint(1, 4))
    body += [f"    temp_{reg} = 1;", f"    var_{reg} = f();", "    var_s0 = g();", "    other = 3;"][: rng.randint(1, 4)]
    if rng.random() < .05:
        body.append("    if (c) { return 0; }")
    val = rng.choice([f"temp_{reg}", "other", f"(s32) var_s0", "arg0", "arg1", "1", f"temp_{reg}"])
    tail = f"    return {val};"
    if rng.random() < .05:
        tail = "    return;"
    if rng.random() < .05:
        tail += "\n    x = 1;"
    name = "func_80001234" if rng.random() < .95 else "missing"
    return f"{ret} {name}({params}) {{\n" + "\n".join(body) + f"\n{tail}\n}}\n", name


def variants(rng):
    reg = rng.choice(["s0", "s1", "s2", "s0", "s0"])
    asm = asm_text(rng, reg)
    src, name = source_text(rng, reg)
    return [src, name, asm if rng.random() < .97 else ""]


def returned(rng):
    return [asm_text(rng)]


FUNCTIONS = {"returned_register_local.variants": variants, "returned_register_local.returned_register": returned}
