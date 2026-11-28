"""Generators for measured_mmio_polling (tests/module_diff.py): the test's draft and assembly with random breakages."""
import random

STATUS = '0xA4400020'
OUTPUT = '0xA5400040'


def source(rng, status, output):
    ghost = rng.random() < .9
    g = "    void *ghost;\n" if ghost else ""
    proto = "M2C_UNK resume(void *, M2C_UNK, void *); /* extern */\n" if ghost else ""
    cast = rng.choice(["(void *)", "(volatile u32 *)", "(s32 *)", "(u32 *)"])
    mask = rng.choice(["3", "3", "0x3", "1", "3U"])
    setup = f"    ghost = (void *)0xA4400000;\n" if ghost else ""
    gu = f"        ghost = (void *){status};\n" if ghost else ""
    args = f"ghost, {output}, saved" if ghost else ""
    base = rng.choice(["device", "gDev"])
    body = (f"{proto}void poll(void) {{\n    void *saved;\n{g}    saved = M2C_FIELD(&{base}, {rng.choice(['s32 *', 'u8 **'])}, 0x18) + 8;\n"
            f"    if (*{cast}{status} & {mask}) {{ do {{ }} while (*{cast}{status} & {mask}); }}\n"
            f"    *{cast}{output} = M2C_FIELD(saved, s32 *, 4) | 0x20000000;\n{setup}"
            f"    if (*{cast}{status} & {mask}) {{\n{gu}        do {{ }} while (*{cast}{status} & {mask});\n    }}\n"
            f"    *{cast}{output} = M2C_FIELD(saved, s32 *, 4);\n    resume({args});\n    *{cast}{status} = 2;\n    mask |= 16;\n}}\n")
    return body


def loop(label, mask):
    return f"andi $v0, $v1, {mask}\nbeqz $v0, .Lexit{label}\nlui $a0, ({STATUS} >> 16)\nori $a0, $a0, ({STATUS} & 0xFFFF)\n.Lloop{label}:\nlw $v1, 0($a0)\nandi $v0, $v1, {mask}\nbnez $v0, .Lloop{label}\nnop\n.Lexit{label}:\n"


def asm(rng, status=STATUS, output=OUTPUT, mask="3"):
    text = (f"lui $v0, %hi(device + 0x18)\nlw $v0, %lo(device + 0x18)($v0)\nlui $v1, ({status} >> 16)\nori $v1, $v1, ({status} & 0xFFFF)\nsw $ra, 16($sp)\nlw $v1, 0($v1)\naddiu $a2, $v0, 8\n"
            + loop(1, mask) + f"lui $a1, ({output} >> 16)\nori $a1, $a1, ({output} & 0xFFFF)\nlui $a0, ({status} >> 16)\nlw $v0, 4($a2)\nori $a0, $a0, ({status} & 0xFFFF)\nlui $v1, (0x20000000 >> 16)\nor $v0, $v0, $v1\nsw $v0, 0($a1)\nlw $v1, 0($a0)\n"
            + loop(2, mask) + f"lw $v1, 4($a2)\nlui $v0, ({output} >> 16)\nori $v0, $v0, ({output} & 0xFFFF)\njal resume\nsw $v1, 0($v0)\nlui $a1, ({status} >> 16)\nori $a1, $a1, ({status} & 0xFFFF)\naddiu $v0, $zero, 2\nsw $v0, 0($a1)\n")
    return text


def mutate(rng, text):
    r = rng.random()
    if r < .55:
        return text
    pairs = [("lw $v1, 0($v1)", "lw $v1, 0($a1)"), ("sw $v0, 0($a1)\nlw $v1, 0($a0)", "sw $v0, 0($a1)\nlw $v1, 0($a1)"), ("jal resume\nsw $v1, 0($v0)", "jal resume\nnop"),
             ("addiu $a2, $v0, 8", "addiu $a2, $v0, 9"), ("addiu $v0, $zero, 2", "addiu $v0, $zero, 3"), ("lw $v0, 4($a2)", "lw $v0, 8($a2)"),
             ("andi $v0, $v1, 3", "andi $v0, $v1, 1"), ("nop\n", "nop # c\n"), ("lui $v0", "/* c */ lui $v0"), ("$v0", "$2"), ("$a0", "$4"), ("bnez", "beqz")]
    old, new = rng.choice(pairs)
    return text.replace(old, new, 1)


def args_rewrite(rng):
    status, output = STATUS, OUTPUT
    if rng.random() < .1:
        output = status
    src = source(rng, status, output)
    a = mutate(rng, asm(rng, status, output))
    header = rng.choice(["", "", "", "int resume(int);", "int __m2c_poll_status;"])
    if rng.random() < .05:
        src = src.replace("poll(void)", "poll(int x)")
    if rng.random() < .05:
        src = src.replace("resume(ghost,", "resume(saved,")
    return [src, rng.choice(["poll"] * 14 + ["zz"]), a, header]


def args_applies(rng):
    return [mutate(rng, asm(rng))]


FUNCTIONS = {"measured_mmio_polling.rewrite": args_rewrite, "measured_mmio_polling.applies": args_applies}
