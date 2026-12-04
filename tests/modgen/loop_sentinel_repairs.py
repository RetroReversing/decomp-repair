"""Generators for loop_sentinel_repairs (tests/module_diff.py): a guarded do-while whose limit the target materializes twice (MIPS asm)
and the C of such a loop."""
from .wave3_m_common import func


def asm_text(rng, value):
    v = rng.choice([value] * 16 + [value + 1, 100])
    lit = rng.choice([str(v), hex(v)])
    op = rng.choice(["ori"] * 2 + ["addiu"] * 3)
    r1, r2 = rng.choice([("$t0", "$t1")] * 16 + [("$t0", "$t0")])
    exit_op = rng.choice(["beq"] * 20 + ["bne", "bnez"])
    pad = [rng.choice(["nop", "lw $v0, 0($sp)", "addu $t2, $t3, $t4"] * 6 + ["jal foo", "move $t0, $a1"]) for _ in range(rng.choice([0, 0, 1, 2, 3, 15]))]
    lines = [f"{op} {r1}, $zero, {lit}", *pad]
    lines.append(f"{exit_op} $a0, {r1}, .Lexit" if exit_op != "bnez" else f"bnez {r1}, .Lexit")
    lines += ["nop", f"{rng.choice(['ori', 'addiu'])} {r2}, $zero, {lit}", ".Lloop:" if rng.random() < .93 else ".Lx:", "lw $v0, 0($a1)", "addiu $a1, $a1, 4",
              rng.choice([f"bne $a2, {r2}, .Lloop", f"bne $a2, {r2}, .Lloop", f"bne {r2}, $a2, .Lloop", "bne $a2, $a3, .Lloop", f"bne $a2, {r2}, .Lexit"][:rng.choice([3, 3, 3, 3, 3, 3, 3, 4, 5])]), "nop", ".Lexit:", "jr $ra"]
    if rng.random() < .1:
        lines.insert(rng.randint(0, len(lines)), rng.choice(["glabel f", "/* 0 */ nop", "bad line!", ".L0:"]))
    return "\n".join(lines) + "\n"


def args(rng):
    value = rng.choice([256, 4096, 0x1000, 60000, 300])
    asm = asm_text(rng, value)
    lit = rng.choice([str(value)] * 6 + [hex(value), f"{value}u", f"{value}U", "0x%X" % value, "7", str(value + 1)])
    inner_lit = lit if rng.random() < .9 else rng.choice([str(value), "5", f"{value}u"])
    guard_extra = rng.choice(["", "", "", "retry:\n        ", "        x = 1;\n"])
    do = f"do {{\n            *p++ = 0;\n        }} while (n != {inner_lit});"
    if rng.random() < .1:
        do = "{ " + do + " }"
    body = f"    if (a != {lit}) {{\n        {guard_extra}{do}\n    }}"
    if rng.random() < .15:
        body = "    { " + body + " }"
    if rng.random() < .1:
        body += "\n    if (b != %s) {\n        do { q++; } while (m != %s);\n    }" % (lit, lit)
    src = func(rng, body)
    arch = rng.choice(["mips"] * 9 + ["arm", None])
    header = rng.choice(["", "", "", "int repair_sentinel;\n", "volatile int z;\n"])
    if rng.random() < .05:
        asm = ""
    return [src, "func_80001234" if rng.random() < .97 else "g", header, arch, asm]


FUNCTIONS = {"loop_sentinel_repairs.variants": args, "loop_sentinel_repairs.target_sentinels": lambda rng: [asm_text(rng, rng.choice([256, 4096, 300]))]}
