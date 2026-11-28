"""Generators for mips_pointer_lifetime (tests/module_diff.py). The real function answers dicts, so the generator carries `.python`."""
from decomprepair import mips_pointer_lifetime as real


def python_read(asm):
    return [(r["offset"], r["callee"], r["ordinal"]) for r in real.read(asm)]


OFFS = ["0x10", "16", "8", "0x1c", "12", "0x0", "4", "0"]
SLOTS = ["0x18", "24", "0x1c", "20"]
REGS = ["$s0", "$s1", "$t0", "$t1", "$v0", "$a1", "$t9"]
CALLEES = ["func_80001000", "bar", "foo"]
NOISE = ["addiu $sp, $sp, -0x20", "move $a1, $s0", "nop", "lw $t2, 0x4($a1)", "sw $ra, 0x1c($sp)", "beqz $v0, .L1", "jr $ra", "jalr $t9",
         "li $t0, 1", "addu $t3, $t3, $t4", "j .L2", "sw $a1, 0x20($sp)"]
PRE = ["", "", "/* 10 80001000 8E100010 */ ", "/* a b c */", "  ", "\t", "/*x*/ /*y*/ "]


def deco(rng, line):
    return rng.choice(PRE) + line + rng.choice(["", "", " ", "  "])


def block(rng):
    off, slot, a, b = rng.choice(OFFS), rng.choice(SLOTS), rng.choice(REGS), rng.choice(REGS)
    callee = rng.choice(CALLEES)
    base = rng.choice(["$v0", "$s2", "$t3", "$a1"])
    lines = [f"lw {a}, {off}($a0)"]
    lines += [rng.choice(NOISE) for _ in range(rng.choice([0, 0, 1, 2]))]
    lines += [f"sw {a}, {slot}($sp)" if rng.random() < .93 else f"sw {a}, 0x99($sp)"]
    lines += [rng.choice(NOISE[:5]) for _ in range(rng.choice([0, 1, 2, 3]))]
    pre = [f"lw {b}, {slot}($sp)"]
    mid = [rng.choice(NOISE[:5]) for _ in range(rng.choice([0, 0, 1]))]
    if rng.random() < .1:
        mid.append(f"addu {b}, {b}, $zero")  # redefines the restored register
    post = [f"sw {b}, {off}({base})"]
    call = [f"jal {callee}", "nop"]
    r = rng.random()
    if r < .4:
        tail = pre + call + mid + post
    elif r < .7:
        tail = pre + mid + post + call
    else:
        tail = pre + mid + call + post
    if rng.random() < .1:
        tail += [f"jal {rng.choice(CALLEES)}", "nop"]  # a second call
    tail += [rng.choice(NOISE[:5]) for _ in range(rng.choice([0, 1, 2]))]
    tail += [f"sw $zero, {off}({base if rng.random() < .93 else '$t8'})"] if rng.random() < .93 else []
    return lines + tail


def read(rng):
    lines = []
    for _ in range(rng.choice([0, 1, 1, 1, 2, 3])):
        lines += block(rng)
        lines += [rng.choice(NOISE) for _ in range(rng.choice([0, 3, 9]))]
        if rng.random() < .1:
            lines += lines[-rng.randint(1, 4):]  # repeated text
    if rng.random() < .15:
        lines = [rng.choice(NOISE) for _ in range(rng.randint(0, 20))] + lines
    sep = rng.choice(["\n", "\n", "\r\n", "\n\n", "\r", "\x0b", "\x1c"])
    asm = sep.join(deco(rng, l) for l in lines) + rng.choice(["", "\n"])
    if rng.random() < .03:
        asm = asm.replace("0x10", "010")
    return [asm]


read.python = python_read
FUNCTIONS = {"mips_pointer_lifetime.read": read}
