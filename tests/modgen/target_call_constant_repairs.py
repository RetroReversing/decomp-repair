"""Generators for target_call_constant_repairs (tests/module_diff.py): two calls of one callee with a literal first argument, and assembly where the
delay slot (or both branch arms of a diamond) sets `$a0` to a constant."""
from .wave3_m_common import func


def straight(rng):
    return rng.choice(["nop", "addu $t0, $t1, $t2", "lw $v0, 4($sp)", "move $t1, $t2", "sll $t0, $t0, 2", "sw $t0, 0($a1)", "andi $t0, $t1, 3"])


def imm(rng, v):
    return rng.choice([f"addiu $a0, $zero, {v}"] * 12 + [f"ori $a0, $zero, {hex(v)}", f"daddiu $a0, $zero, {v}", "addiu $a0, $zero, -1", "addiu $a0, $zero, 40000",
                                                      f"addiu $a1, $zero, {v}", "addiu $a0, $zero, 99999999999999999999999999999999999999999", f"addiu $a0, $zero, 0x{v:X}"])


def asm_args(rng):
    callee = rng.choice(["foo", "foo", "bar_1"])
    v = rng.choice([5, 7, 16, 3, 255])
    kind = rng.random()
    lines = []
    if kind < .5:
        for _ in range(rng.choice([1, 2, 2, 2, 2, 3])):
            lines += [f"jal {callee}", imm(rng, v if rng.random() < .93 else v + 1) if rng.random() < .85 else straight(rng)]
    else:
        pad = [straight(rng) for _ in range(rng.randint(0, 2))]
        lines += ["lw $v0, 0($sp)", rng.choice(["beqz $v0, .L2"] * 6 + ["bne $v0, $zero, .L2", "beq $v0, $a1, .L2", "jr $a1", "bnez $v0, .L9"]),
                  imm(rng, v)] + pad + ["j .L3", straight(rng), ".L2:"] + [straight(rng)] + [".L3:", f"jal {callee}", rng.choice(["nop"] * 6 + ["move $a0, $t0", straight(rng)])]
        if rng.random() < .1:
            lines.insert(rng.randint(0, len(lines)), rng.choice(["bnez $v0, .L2", "j .L3", "beqz $t0, .L3"]))
        if rng.random() < .05:
            lines.append("jr $t9")
    lines.append(rng.choice(["jr $ra", "jr $ra", "nop"]))
    asm = "\n".join(lines) + "\n"
    if rng.random() < .1:
        asm = rng.choice(["glabel f\n", "/* 0 */ nop\n", ".L0:\n"]) + asm
    if rng.random() < .03:
        asm = ".word 1\n" + asm
    return asm, callee, v


def variants(rng):
    asm, callee, v = asm_args(rng)
    first = rng.choice(["3", "0x3", "3u", "9", "0x10", "16", str(v), "0x%X" % v, "1.5", "x"])
    second = first if rng.random() < .85 else rng.choice(["3", "9", "4"])
    tails = [rng.choice([", x", ", 1", ")", " , y", ")"]) for _ in range(2)]
    calls = [f"    {callee}({first}{tails[0]};" if tails[0] != ")" else f"    {callee}({first});", f"    {callee}({second}{tails[1]};" if tails[1] != ")" else f"    {callee}({second});"]
    calls = [c if c.rstrip().endswith(");") else c.rstrip(";") + ");" for c in calls]
    if rng.random() < .1:
        calls.append(f"    {callee}(9);")
    if rng.random() < .05:
        calls.pop()
    src = func(rng, "\n".join(calls))
    return [src, "func_80001234" if rng.random() < .97 else "g", asm]


FUNCTIONS = {"target_call_constant_repairs.variants": variants}
