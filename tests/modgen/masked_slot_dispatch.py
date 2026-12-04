"""Generators for masked_slot_dispatch: the m2c draft, the measured listing (both call layouts) and its jump table."""
import struct

from . import common

K = common.test_constants("masked_slot_dispatch")
SOURCE, ASM = K["SOURCE"], K["ASM"]
CASES = (".Lflag3", ".Lflag4", ".Lflag3", ".Lflag4", ".Ldefault", ".Ldefault", ".Lflag9", ".Lflag10", ".Lflag11")
DATA = "dlabel jtbl_80002000\n" + "".join(f".word {label}\n" for label in CASES)
S_EDITS = [("0x8000", "0x8001"), ("goto test;", "goto other;"), ("0x22", "0x23"), ("0x11", "0x12"), ("i += 1;", "i += 2;"), ("stride += 0x24", "stride += 0x25"),
           ("s32 mask)", "s32 mask2)"), ("M2C_UNK c", "s32 c"), ("extern M2C_UNK offsets;", "extern int offsets;"), ("M2C_UNK invoke(s32, s32, s32, M2C_UNK);", "void invoke(void);"),
           ("M2C_FIELD(&state, u16 *, 20)", "M2C_FIELD(&state, u16 *, 22)"), ("case 10:", "case 12:"), ("j = 0;", "j = 1;"), ("visit", "visitor"), ("value", "displacement"),
           ("(s32) M2C_FIELD(slots, u16 *, 4) > 0", "(s32) M2C_FIELD(slots, u16 *, 4) > 1"), ("default:", "case 99:")]
A_EDITS = [("0x8000", "0x10"), ("jal invoke", "jal other"), ("0x24", "0x28"), ("lhu $v0, 0x4($s3)", "lhu $v0, 0x6($s3)"), ("andi $v0, $v0, 0x1000", "andi $v0, $v0, 0x1001"),
           ("j .Ltest", "j .Ladvance"), ("beqz $v0, .Ldefault", "beqz $v0, .Ladvance"), ("$fp", "$s8"), ("addiu $v1, $s0, -0x3", "addiu $v1, $s0, -0x4"), ("sltiu $v0, $v1, 0x9", "sltiu $v0, $v1, 0xA"),
           ("addu $a2, $s6, $a2", "nop"), ("lbu $v1, %lo(state + 16)", "lbu $v1, %lo(state + 17)"), ("bnel", "bne"), ("addiu $s1, $s1, 0x2", "addiu $s1, $s1, 0x4"),
           ("addiu $fp, $fp, %lo(jtbl_80002000)", "addiu $fp, $fp, %lo(jtbl_80002004)")]
D_EDITS = [(".word .Ldefault", ".word .Lflag4"), (".word .Lflag9", ".word .Lflag10"), ("dlabel jtbl_80002000", "dlabel other")]


def mk(rng):
    src, asm = SOURCE, ASM
    extra = rng.random() < .5
    if extra:
        src = (src.replace("invoke(s32, s32, s32, M2C_UNK)", "invoke(s32, s32, M2C_UNK, M2C_UNK, s32)")
               .replace("s32 b, M2C_UNK c, s32 mask)", "M2C_UNK b, M2C_UNK c, s32 mask, s32 out)")
               .replace("a + displacement, b + displacement, c)", "a + displacement, b, c, out + displacement)"))
        asm = asm.replace("addu $a2, $s6, $a2", "sw $v0, 0x10($sp)")
    return common.mutate(rng, src, S_EDITS, rounds=(0, 0, 0, 1, 1)), common.mutate(rng, asm, A_EDITS, rounds=(0, 0, 0, 1, 1))


def rewrite(rng):
    src, asm = mk(rng)
    data = common.mutate(rng, DATA, D_EDITS, rounds=(0, 0, 0, 0, 1))
    if rng.random() < .04:
        data = ""
    header = rng.choice([""] * 8 + ["extern u8 state[];", "int __m2c_slot_x;", "void invoke(void);"])
    return [src, rng.choice(["visit"] * 12 + ["other"]), asm, data, header]


def applies(rng):
    return [mk(rng)[1]]


def variants_args(rng):
    src, asm = mk(rng)
    labels = {label: 0x80000100 + index * 4 for index, label in enumerate(sorted(set(CASES)))}
    for label, addr in labels.items():
        asm = asm.replace(label + ":\n", f"{label}:\n/* 00 {addr:08X} 00000000 */ ")
    big = rng.random() < .8
    table = b"".join(struct.pack(">I" if big else "<I", labels[label]) for label in CASES)
    if rng.random() < .1:
        table = table[:-4] + struct.pack(">I", 0x80000100)
    if rng.random() < .04:
        table = table[:20]
    sym = "jtbl_80002000" if rng.random() < .93 else "other"
    return [src, "visit", asm, rng.choice([""] * 6 + ["extern u8 state[];"]), rng.random() < .95, sym, table, big]


def python(source, name, asm, header, has_reader, data_symbol, data, big_endian):
    from decomprepair import masked_slot_dispatch as m
    reader = (lambda sym, n: data if sym == data_symbol else None) if has_reader else None
    return m.variants(source, name, asm, header, read_data=reader, big_endian=big_endian)


variants_args.python = python
FUNCTIONS = {"masked_slot_dispatch.rewrite": rewrite, "masked_slot_dispatch.applies": applies, "masked_slot_dispatch.variants": variants_args}
