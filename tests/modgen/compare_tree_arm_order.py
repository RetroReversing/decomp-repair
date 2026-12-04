"""Generators for compare_tree_arm_order (tests/module_diff.py): a MIPS compare tree and a switch whose arms are shuffled."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate  # noqa: E402

ASM = '''
glabel run
lui   $v0, %hi(D_80000000)
lhu   $v1, %lo(D_80000000)($v0)
addiu $v0, $zero, 0x3
beq   $v1, $v0, .Lthree
slti  $v0, $v1, 0x4
beqz  $v0, .Lhigh
addiu $v0, $zero, 0x1
beq   $v1, $v0, .Lone
nop
j     .Lend
nop
.Lhigh:
addiu $v0, $zero, 0x8
beq   $v1, $v0, .Leight
addiu $v0, $zero, 0x20
bne   $v1, $v0, .Lend
nop
jal   f0
nop
j     .Lend
nop
.Lone:
jal   f1
nop
j     .Lend
nop
.Leight:
jal   f8
nop
j     .Lend
nop
.Lthree:
jal   f3
nop
.Lend:
jr    $ra
nop
endlabel run
'''

ASM_EDITS = [("0x8", "8"), ("beq   $v1, $v0, .Lone", "beql  $v1, $v0, .Lone"), ("beqz  $v0", "bnez  $v0"),
             ("slti  $v0, $v1, 0x4", "sltiu $v0, $v1, 0x4"), ("0x20", "32"), (".Lone", ".Lnone"), ("nop\n.Lhigh", "slti $v0, $v1, 0x4\n.Lhigh"),
             ("0x3\n", "010\n"), ("$v1, $v0, .Lthree", "$v1, $v0, .Lthree # note"), ("jal   f3", "/* c */ jal   f3"),
             ("j     .Lend", "b     .Lend"), ("bne", "beq"), ("addiu $v0, $zero, 0x20", "li $v0, 0x20")]

ARMS = {"1": "f1();", "3": "f3();", "8": "f8();", "0x20": "f0();", "5": "f5();", "0x2A": "f2();"}


def source(rng):
    keys = list(ARMS)
    rng.shuffle(keys)
    keys = keys[:rng.randint(3, 6)]
    out = ["void run(void)\n{\n  switch (D_80000000)\n  {\n"]
    for k in keys:
        label = rng.choice([k, k, k + "U", k + "u"]) if k[0].isdigit() else k
        out.append(f"    case {label}:\n      {ARMS[k]}\n")
        if rng.random() < .9:
            out.append("      " + rng.choice(["break;", "break;", "break;", "return;"]) + "\n")
        if rng.random() < .12:
            out.append("    case 0:\n      break;\n")
    if rng.random() < .3:
        out.append("    default:\n      break;\n")
    out.append("  }\n}\n")
    text = "".join(out)
    return mutate(rng, text, [("case 3:", "case 03:"), ("switch (", "switch(\n"), ("  {\n    case", "  {\n    int q;\n    case"),
                              ("break;", "{ break; }"), ("f8();", "if (a) { f8(); }")], rounds=(0, 0, 0, 1))


def args(rng):
    asm = mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .05:
        asm = ""
    return [source(rng), rng.choice(["run"] * 30 + ["nope"]), asm]


FUNCTIONS = {"compare_tree_arm_order.variants": args}
