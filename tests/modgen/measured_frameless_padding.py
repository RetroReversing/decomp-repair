"""Generators for measured_frameless_padding (tests/module_diff.py): a frameless leaf and the measured rows, varied."""
from . import common

SOURCE = """void fill(s8 *dst, s8 value, s32 count) {
    s32 index;
    index = count - 1;
    if (count != 0) {
        do { *dst = value; index -= 1; dst += 1; } while (index != -1);
    }
}"""


def variants(rng):
    size = rng.choice([8, 8, 16, 24, 32, 12, 40, 0, 8])
    delta = 0 if rng.random() < .93 else rng.choice([-4, 4, 8])
    body_t = ["beqz $a2, 0x20", "addiu $v0, $a2, -1", "addiu $v1, $zero, -1", "sb $a1, ($a0)", "addiu $v0, $v0, -1",
              "bne $v0, $v1, 0x10", "addiu $a0, $a0, 1"]
    cand = list(body_t)
    for i, line in enumerate(body_t):
        if line.startswith(("beqz", "bne")):
            a, b = line.rsplit(" ", 1)
            v = int(b, 16)
            cand[i] = f"{a} {hex(v - 4 + delta)}" if rng.random() < .97 else f"{a} 0x{v - 4:X}"
    rows = [(" ", "addiu $sp, $sp, -%d" % size, "")]
    n = len(body_t)
    for i in range(n):
        t, c = body_t[i], cand[i]
        rows.append(("i" if t != c else " ", t, c))
    if rng.random() < .1:
        rows[rng.randrange(1, len(rows))] = ("r", "sb $a1, ($a0)", "sb $a2, ($a0)")
    if rng.random() < .1:
        rows.insert(rng.randrange(1, len(rows)), (" ", "jal foo", "jal foo"))
    if rng.random() < .1:
        rows.insert(rng.randrange(1, len(rows)), (" ", "sw $a0, 0x10($sp)", "sw $a0, 0x10($sp)"))
    rows.append((" ", "jr $ra", "jr $ra"))
    last = size if rng.random() < .95 else size + 8
    rows.append(("|", "addiu $sp, $sp, %d" % last, "nop" if rng.random() < .95 else "addiu $sp, $sp, 8"))
    if rng.random() < .05:
        rows.pop()
    if rng.random() < .05:
        rows = rows[1:]
    src = SOURCE
    if rng.random() < .15:
        src = src.replace("s32 index;", rng.choice(["volatile s32 index;", "s32 index; asm(\"nop\");", "s32 index;"]))
    if rng.random() < .1:
        src += "\n" + common.c_text(rng, 5)
    header = rng.choice([""] * 6 + ["#define __repair_unused_frame other", "extern s32 q;"])
    return [src, rng.choice(["fill"] * 9 + ["nope"]), header, [tuple(r) for r in rows]]


FUNCTIONS = {"measured_frameless_padding.variants": variants}
