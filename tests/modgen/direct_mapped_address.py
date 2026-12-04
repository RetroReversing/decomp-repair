"""Generators for direct_mapped_address (tests/module_diff.py): the two-range direct-mapped assembly and its m2c-shaped C."""
from . import common

ASM = '''addiu $sp, $sp, -24
lui $v1, 0x1fff
ori $v1, $v1, 0xffff
lui $v0, 0x8000
subu $v0, $a0, $v0
sltu $v0, $v1, $v0
beqz $v0, .Ldirect
sw $ra, 16($sp)
lui $v0, 0x6000
addu $v0, $a0, $v0
sltu $v0, $v1, $v0
beqz $v0, .Lexit
and $v0, $a0, $v1
jal slow_lookup
nop
j .Lexit
nop
.Ldirect:
and $v0, $a0, $v1
.Lexit:
lw $ra, 16($sp)
jr $ra
addiu $sp, $sp, 24
'''

SOURCE = '''s32 slow_lookup();
s32 translate(s32 addr) {
    s32 result;
    if ((u32) (addr - 0x80000000) > 0x1FFFFFFFU) {
        result = addr & 0x1FFFFFFF;
        if ((u32) (addr + 0x60000000) > 0x1FFFFFFFU) {
            return slow_lookup();
        }
        return result;
    }
    result = addr & 0x1FFFFFFF;
    return result;
}
'''

ASM_EDITS = [("sltu $v0", "slt $v0"), ("jal slow_lookup\nnop", "jal slow_lookup\nmove $a0, $zero"), (".Lexit", ".Ldirect"), ("-24", "-0x18"),
             ("lui $v1, 0x1fff\nori $v1, $v1, 0xffff", "lui $v1, (0x1fffffff >> 16)\nori $v1, $v1, (0x1fffffff & 0xffff)"), ("$a0", "$a1"),
             ("16($sp)", "20($sp)"), ("addiu $sp, $sp, 24", "addiu $sp, $sp, 32"), ("jal ", "glabel x\njal "), ("slow_lookup", "$a0x"),
             ("lui $v0, 0x6000", "LUI $v0, 0x6000"), ("\n", "\n/* c */ ")]
SRC_EDITS = [("addr", "ad"), ("0x1FFFFFFF;", "0x1FFFFFF;"), ("s32 result;", "s32 result; s32 other;"), ("result", "other"), ("slow_lookup();\ns32", "slow_lookup(s32);\ns32"),
             ("translate", "xlate"), ("return slow_lookup();", "return slow_lookup(1);"), ("s32 slow_lookup();\n", ""), ("    s32 result;\n", ""),
             ("return result;\n    }\n    result", "return 0;\n    }\n    result"), ("(u32) (addr - 0x80000000)", "(u32) (addr - 0x80000001)"),
             ("{\n    s32 result;", "{\n    s32 result, q;")]


def _asm(rng):
    return common.mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 0, 0, 1, 1, 2))


def _source(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .25 and "other" not in src:
        src = src.replace("s32 result;", "s32 other;").replace("result", "other")
    return src


def _name(rng):
    return rng.choice(["translate"] * 8 + ["xlate", "missing"])


def applies(rng):
    return [_asm(rng) if rng.random() < .9 else common.c_text(rng)]


def rewrite(rng):
    header = rng.choice([""] * 6 + ["s32 slow_lookup(void);", "extern int other;", "s32 slow_lookup();"])
    return [_source(rng), _name(rng), _asm(rng), header]


FUNCTIONS = {"direct_mapped_address.applies": applies, "direct_mapped_address.rewrite": rewrite}
