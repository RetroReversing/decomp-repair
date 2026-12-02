"""Generators for kmc_buffer_drafts: the two measured KMC listings (labelled) and the m2c drafts of tests/test_typed_buffer_drafts.py."""
import re

from . import common

K = common.test_constants("typed_buffer_drafts")
HALFWORDS, BANK = K["HALFWORDS"], K["BANK"]


def pattern(name):
    from decomprepair import kmc_buffer_drafts as k
    return getattr(k, name).pattern.replace("\\", "")


def with_labels(normalized, base=0x80100DB0):
    labels = {int(i): f".L{base + int(i) * 4:08X}" for i in re.findall(r"@(\d+)", normalized)}
    out = []
    for i, insn in enumerate(normalized.splitlines()):
        if i in labels:
            out.append(labels[i] + ":")
        out.append(re.sub(r"@(\d+)", lambda m: labels[int(m[1])], insn))
    return "\n".join(out)


HALF_ASM = pattern("_HALFWORDS").replace("(?P<buffers>w+)", "spans").replace("(?P=buffers)", "spans").replace("(?P<pages>w+)", "table").replace("(?P=pages)", "table")
BANK_ASM = pattern("_BANK").replace("(?P<tag>d+)", "34").replace("(?P<call>w+)", "patch")
EDITS = [("andi $a0, $a0, 65535", "andi $a0, $a0, 255"), ("slti $v0, $t0, 16", "slti $v0, $t0, 17"), ("sll $v0, $v0, 3", "sll $v0, $v0, 4"),
         ("lhu", "lw"), ("bnel", "bne"), ("bnez $v0, @17", "bnez $v0, @16"), ("jal patch", "jal other"), ("bne $v1, $v0, @29", "bne $v1, $v0, @30"),
         ("addiu $sp, $sp, -48", "addiu $sp, $sp, -56"), ("spans", "buffers"), ("addiu $v0, $zero, 34", "addiu $v0, $zero, 0x22"),
         ("sw $a1", "sw $a2"), ("jr $ra", "jr $t0"), ("addu $a2, $a2, $v0", "addu $a2, $v0, $a2")]
SRC_EDITS = [("0x22", "0x23"), ("0x22", "34"), ("0x64", "0x65"), ("& 0xFF", "& 0xFE"), ("extern M2C_UNK spans;", "extern int spans;"), ("i += 1", "i += 2"),
             ("void copy", "int copy"), ("s32 slot", "u32 slot"), ("patch(value, ptr, id)", "patch(ptr, value, id)"), ("M2C_UNK patch(void *, void *, M2C_UNK); /* extern */", "void patch(void *);"),
             ("index < 0x10", "index < 0x11"), ("cursor += 4;", "cursor += 8;"), ("walk", "walker"), ("copy", "copier"), ("M2C_UNK id", "s32 id")]


def make(rng):
    use_bank = rng.random() < .5
    src = BANK if use_bank else HALFWORDS
    name = "walk" if use_bank else "copy"
    asm = BANK_ASM if use_bank else HALF_ASM
    asm = common.mutate(rng, asm, EDITS, rounds=(0, 0, 0, 0, 1))
    asm = with_labels(asm, rng.choice([0x80100DB0, 0x80000000]))
    if rng.random() < .1:
        asm = asm.replace("\n", "\n/* 1 80100DB0 00000000 */ ", 1)
    src = common.mutate(rng, src, SRC_EDITS, rounds=(0, 0, 0, 1, 1))
    if rng.random() < .04:
        src = src.replace(name, "other", 1)
    header = rng.choice([""] * 8 + ["extern s32 spans;", "extern s32 table;", "void patch(void *, void *, int);", f"void {name}(void);", "int _m2c_buffer_x;"])
    return [src, name, asm, header]


def applies(rng):
    return [make(rng)[2]]


FUNCTIONS = {"kmc_buffer_drafts.variants": make, "kmc_buffer_drafts.applies": applies}
