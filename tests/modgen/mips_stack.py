"""Generators for mips_stack (tests/module_diff.py: frame_growth, pointer_swap, frame_only_gap; the dict answers of
layout and repair_layout are driven by tests/module_diff_stateful.py with the same rows)."""
SAVED = ["$ra", "$fp", "$s0", "$s1", "$s2", "$s8", "$gp", "$s7"]
OTHER = ["$t0", "$a0", "$v0", "$s3"]
REGS = ["$t0", "$t1", "$a0", "$a1", "$v0", "$s0", "$s1", "$s2"]


def num(rng, v):
    return rng.choice([str(v), hex(v)]) if v >= 0 else rng.choice([str(v), "-" + hex(-v)])


def structured(rng):
    """A function with a prologue, body and epilogue; the candidate's frame grows by `delta` (or does not)."""
    frame = rng.choice([0x20, 0x28, 0x30, 0x48, 0x60])
    delta = rng.choice([8, 8, 16, 24, 32, 40, 0, 4, 7])
    saves = rng.sample(SAVED, rng.randint(1, 4))
    rows = []
    rows.append(["s", f"addiu $sp, $sp, {num(rng, -frame)}", f"addiu $sp, $sp, {num(rng, -(frame - delta))}"])
    for k, r in enumerate(saves):
        off = frame - 4 - 4 * k
        rows.append(["s" if rng.random() < .9 else rng.choice(["r", " "]), f"sw {r}, {num(rng, off)}($sp)",
                     f"sw {r}, {num(rng, off - delta + (rng.choice([0, 0, 0, 4]) if rng.random() < .1 else 0))}($sp)"])
    for _ in range(rng.randint(0, 40)):
        if rng.random() < .15:
            off = rng.randint(0, 0x10) * 4
            op = rng.choice(["lw", "sw", "ldc1"])
            r = rng.choice(OTHER + SAVED)
            rows.append([" ", f"{op} {r}, {num(rng, off)}($sp)", f"{op} {r}, {num(rng, off)}($sp)"])
        else:
            rows.append([" ", "nop", "nop"])
    for k, r in enumerate(saves):
        off = frame - 4 - 4 * k
        rows.append(["s", f"lw {r}, {num(rng, off)}($sp)", f"lw {r}, {num(rng, off - delta)}($sp)"])
    rows.append(["s", f"addiu $sp, $sp, {num(rng, frame)}", f"addiu $sp, $sp, {num(rng, frame - delta)}"])
    if rng.random() < .1:
        rows.insert(rng.randint(0, len(rows)), [rng.choice(["r", "s", "d", " "]), "", rng.choice(["", "nop"])])
    if rng.random() < .1:
        rows[rng.randrange(len(rows))][2] += rng.choice(["\n", " ", "x"])
    return rows


def swap_rows(rng):
    a, b = rng.sample(REGS, 2)
    c = rng.choice([r for r in REGS if r not in (a, b)])
    rows = []
    for _ in range(rng.randint(0, 6)):
        kind = rng.random()
        if kind < .5:
            rows.append(["r", f"lw $v0, 0x4({a})", f"lw $v0, 0x4({b})"])
        elif kind < .8:
            rows.append(["r", f"sw $t2, 0x8({b})", f"sw $t2, 0x8({a})"])
        elif kind < .9:
            rows.append(["r", f"move {a}, {c}", f"move {b}, {c}"])
        else:
            rows.append([" ", "nop", "nop"])
    if rng.random() < .1:
        rows.append(["r", "lw $sp, 0x4($sp)", "lw $sp, 0x4($sp)"])
    if rng.random() < .1:
        rows.append(["s", "addiu $a0, $a0, 4", "addiu $a0, $a0, 8"])
    return rows


def noise(rng):
    out = []
    for _ in range(rng.randint(0, 6)):
        out.append([rng.choice([" ", "s", "r", "x"]), rng.choice(["nop", "addiu $sp, $sp, -8", "sw $ra, 4($sp)", "lw $t0, 0x8($t1)", ""]),
                    rng.choice(["nop", "addiu $sp, $sp, -16", "sw $ra, 12($sp)", "lw $t1, 0x8($t0)", ""])])
    return out


def rows(rng):
    r = rng.random()
    if r < .55:
        return structured(rng)
    if r < .8:
        return swap_rows(rng)
    if r < .95:
        return noise(rng)
    return []


def one(gen):
    return lambda rng: [gen(rng)]


FUNCTIONS = {"mips_stack.frame_growth": one(rows), "mips_stack.pointer_swap": one(rows), "mips_stack.frame_only_gap": one(rows)}
