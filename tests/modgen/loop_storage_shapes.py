"""Generators for loop_storage_shapes (tests/module_diff.py): `fresh`, `copy_setup_applies` on asm shaped like the measured copy setup
(and broken variants), and `variants` on sources with and without `do {` loops / `goto` (those with either are left to Python)."""
import random
from . import common
from .wave3_m_common import func


def fresh(rng):
    stem = rng.choice(["__repair_rows", "__repair_row_number", "x", "a.b"])
    src = " ".join(rng.choice([stem, stem + "_", stem + "__", "foo", stem + "x", "(" + stem + ")"]) for _ in range(rng.randint(0, 3)))
    return [src, rng.choice(["", stem + "_", "int " + stem + "___;"]), stem]


def num(rng):
    return rng.choice(["0", "4", "8", "0x4", "0x10", "12", "4u", "0x0"])


def copy_asm(rng):
    base, count = rng.choice(["$t0", "$t1", "$8", "$t2"]), rng.choice(["$t1", "$t0", "$t3", "$9"])
    if rng.random() < .85 and base == count:
        count = "$t4"
    n = [num(rng) for _ in range(6)]
    pre = [f"move {base}, $a0", f"lw $v0, {n[0]}({base})", f"sw $v0, {n[1]}($a1)", f"lw $v0, {n[2]}({base})", f"move {count}, $zero",
           f"sw $v0, {n[3]}($a1)", f"lw $v0, {n[4]}({base})", f"move $a3, {base}", f"move $a2, $a1", f"sw $v0, {n[5]}($a1)", ".L80001000:"]
    loop = [f"addiu {count}, {count}, {rng.choice(['1', '0x1'])}", f"addiu $a3, $a3, {rng.choice(['4', '0x4'])}", f"sw $v0, {num(rng)}($a2)",
            f"slti $v0, {count}, {rng.choice(['3', '4', '0x10'])}", "bnez $v0, " + rng.choice([".L80001000", ".L80001000", ".L80002000"]),
            f"addiu $a2, $a2, {rng.choice(['4', '0x4'])}"]
    lines = pre + loop
    if rng.random() < .3:
        lines[0] = f"addu {base}, $a0, $zero"
    if rng.random() < .15:
        del lines[rng.randrange(len(lines))]
    out = []
    for i, l in enumerate(lines):
        if rng.random() < .3:
            l = f"/* {i * 4:X} 80001{i:03X} 00000000 */ " + l
        if rng.random() < .1:
            l += " # note"
        out.append(rng.choice(["", "  "]) + l.replace(", ", rng.choice([", ", ",  "]), 1))
        if rng.random() < .08:
            out.append("")
    if rng.random() < .1:
        out = [x.replace("$", "$$", 1) if False else x for x in out]
    return "\n".join(out) + "\n"


def applies(rng):
    return [copy_asm(rng) if rng.random() < .9 else common.c_text(rng)]


def variants(rng):
    body = common.c_text(rng, 6)
    r = rng.random()
    if r < .1:
        body += " do { x++; } while (x < 3);"
    elif r < .2:
        body += " goto L1; L1: x = 0;"
    elif r < .25:
        body += " /* do { */ // goto"
    return [func(rng, body), "func_80001234", rng.choice(["", "#define X 1\n"]), rng.choice([None, "mips", "arm"])]


FUNCTIONS = {"loop_storage_shapes.fresh": fresh, "loop_storage_shapes.copy_setup_applies": applies, "loop_storage_shapes.variants": variants}
