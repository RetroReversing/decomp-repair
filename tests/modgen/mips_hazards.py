"""Generators for mips_hazards (tests/module_diff.py)."""
OPS = ["b", "j", "beq $a0, $a1,", "bne $t0, $zero,", "bnez $v0,", "bc1t", "beql $a0, $a1,", "lw $a0, 0($sp)", "jal", "bgez $s0,"]
TARGETS = ["0x{n:x}", "func+0x{n:x}", ".L{n:x}", "loc_0x{n:x}", "_f+0x{n:x}", "0x{n:X}"]
PLAIN = ["lw $a0, 0($sp)", "addiu $sp, $sp, -8", "move $v0, $zero", "jr $ra", "sw $t0, 4($a0)"]


def target(rng, n):
    return rng.choice(TARGETS).format(n=n)


def pair(rng):
    """Two renderings of a branch with the label moved by one word (or by something else)."""
    op = rng.choice(OPS)
    sp = rng.choice([" ", "  ", "\t"])
    base = rng.choice([0x10, 0x80, 0xfffc, 0])
    fmt = rng.choice(TARGETS)
    dx = rng.choice([4, 4, 4, -4, 8, 0, 4])
    a = op + sp + fmt.format(n=base)
    b = (op if rng.random() < .9 else rng.choice(OPS)) + sp + (fmt if rng.random() < .9 else rng.choice(TARGETS)).format(n=max(base + dx, 0))
    return a, b


def rows_witness(rng):
    if rng.random() < .04:
        bad = rng.choice([None, [], "x", [" ", "a"], ["~", "a", "b", "c"], [["a"], "b", "c"], [None, "a", "b"], "abc", [" ", " ", "nop"]])
        return [rng.choice([None, [], "x", [bad]])]
    rows = []
    for _ in range(rng.randint(0, 3)):
        a = rng.choice(PLAIN)
        rows.append([" ", a, a] if rng.random() < .8 else ["~", a, rng.choice(PLAIN)])
    for _ in range(rng.choice([0, 1, 1, 1, 2, 3, 9])):
        if rng.random() < .75:
            a, b = pair(rng)
        else:
            a, b = rng.choice(PLAIN), rng.choice(PLAIN)
        rows.append([rng.choice(["~", "+", "-"]), a, b])
    if rng.random() < .85:
        rows.insert(rng.randint(0, len(rows)), [rng.choice(["~", " ", "-"]), rng.choice(["nop", " nop ", "nop", "addiu"]), rng.choice(["nop", "nop", "lw $a0, 0($sp)"])])
    if rng.random() < .15:  # a label movement that is paired with a matching change elsewhere, or not
        rows.append(["~", "nop", "move $v0, $zero"])
        rows.append(["~", "move $v0, $zero", "nop"])
    rng.shuffle(rows) if rng.random() < .3 else None
    return [rows]


FUNCTIONS = {"mips_hazards.rows_witness": rows_witness}
