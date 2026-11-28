"""Generators for const_read_repairs (tests/module_diff.py): typed pointer parameters read or written, m2c's M2C_FIELD reads
and writes, and MIPS prologues with argument loads before or after the saves."""
import random

REG = ["$s0", "$fs0", "$ra", "$s1", "$v0", "$fs1"]


def params(rng):
    out = []
    for i in range(rng.randint(1, 4)):
        out.append(rng.choice([f"f32 *p{i}", f"void *p{i}", f"s32 *p{i}", f"const f32 *p{i}", f"V3 *p{i}", f"s32 a{i}", f"u8 *p{i}", f"unsigned char *p{i}"]))
    return out


def stmt(rng, names):
    n = rng.choice(names)
    return rng.choice([
        f"x = M2C_FIELD({n}, f32 *, {rng.choice([0, 4, 8])});",
        f"M2C_FIELD({n}, f32 *, 0) = x;",
        f"M2C_FIELD({n}, s32 *, 4) += 1;",
        f"M2C_FIELD({n}, const f32 *, 4) = y;",
        f"x = {n}[1] * 0.5f;", f"{n}[0] = x;", f"*{n} = y;", f"*{n}++ = y;", f"x += {n}->a;", f"{n}->b = x;", f"{n}->c++;", f"g(&{n}->d);",
        f"h({n});", f"h(1, {n}, 2);", f"{n} += 2;", f"x = *({n} + 2);", f"y = M2C_FIELD({n}, u8 *, 1) + M2C_FIELD({n}, u8 *, 2);",
        f"*({n} + 1) = 4;", f"({n})->e |= 1;", f"x = {n}[i] == 2;", f"{n}[2] <<= 1;"])


def src(rng):
    ps = params(rng)
    names = [p.replace("*", " ").split()[-1] for p in ps]
    body = "\n".join("    " + stmt(rng, names) for _ in range(rng.randint(1, 5)))
    s = f"s32 {rng.choice(['f', 'f', 'g'])}({', '.join(ps)}) {{\n    f32 x;\n    f32 y;\n\n{body}\n    return 1;\n}}\n"
    if rng.random() < .1:
        s = s.replace("(", " (", 1)
    if rng.random() < .05:
        s = "#if 1\n" + s
    return s


def asm_text(rng):
    lines = ["glabel f", "/* 0 80000000 27BDFFB8 */  addiu      $sp, $sp, -0x48"]
    for _ in range(rng.randint(0, 7)):
        k = rng.randrange(8)
        if k < 3:
            lines.append(f"/* 4 80000004 AFBF0010 */  {rng.choice(['sw', 'sd', 'swc1', 'sdc1'])}  {rng.choice(REG)}, 0x{rng.randrange(0, 60, 4):X}($sp)")
        elif k < 6:
            lines.append(f"    {rng.choice(['lw', 'lwc1', 'lbu', 'ld'])}  {rng.choice(REG)}, 0x{rng.randrange(0, 60, 4):X}($a{rng.randint(0, 4)})")
        elif k == 6:
            lines.append(f"    {rng.choice(['jal g', 'jr $ra', 'beq $v0, $zero, .L1', 'j .L2', 'b .L3', 'bnez $a0, .L1'])}")
        else:
            lines.append("    nop")
    return "\n".join(lines) + "\n"


def variants_args(rng):
    return [src(rng), rng.choice(["f"] * 8 + ["g", "other"]), asm_text(rng)]


def early_args(rng):
    return [rng.choice([asm_text(rng), asm_text(rng), ""])]


FUNCTIONS = {"const_read_repairs.variants": variants_args, "const_read_repairs.early_load": early_args}
