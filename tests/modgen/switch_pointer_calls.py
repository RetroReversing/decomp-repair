"""Generators for switch_pointer_calls: the m2c draft with its shared-call switch, the measured listing and its jump table."""
import struct

from . import common

K = common.test_constants("switch_pointer_calls")
SOURCE, ASM = K["SOURCE"], K["ASM"]
DATA = ("dlabel jtbl_80002000\n" + ".word .Lindexed\n" * 6 + ".word .Lexit\n" * 16 + "".join(f".word .Larm{arm}\n" for arm in range(22, 27)))
S_EDITS = [("arg1 & 0xFF; \n", "arg1 & 0xFE;\n"), ("case 22:", "case 21:"), ("0x2C4", "0x2C5"), ("goto send;", "goto load_kind;", ), ("consume(dest, kind, row)", "consume(dest, row, kind)"),
           ("extern M2C_UNK data_bank;", "extern M2C_UNK other;"), ("M2C_UNK consume(void *, s32, s32);", "M2C_UNK consume(void *, s32);"),
           ("0x100", "0x101"), ("kind = arg0 & 0xFF;", "kind = arg0 & 0xFE;"), ("u32 selector", "s32 selector"), ("case 4:\n", "case 4:\n        kind = 0;\n"),
           ("dest = &data_bank + 0x300", "dest = &data_bank + 0x30"), ("dispatch", "dispatcher"), ("goto load_kind;\n    case 24", "goto send;\n    case 24")]
A_EDITS = [("jal consume", "jal other"), ("andi $a1, $t0, 0xFF\njal", "nop\njal"), ("0x1B", "0x1C"), ("%hi(data_bank + 0xA0)", "%hi(data_bank + 0xA4)"),
           ("sll $a0, $a0, 6\naddiu", "sll $a0, $a0, 7\naddiu"), ("j .Lcall\nandi", "j .Lexit\nandi"), ("0x300", "0x304"), ("sll $v0, $v1, 1", "sll $v0, $v1, 2"),
           ("addiu $sp, $sp, 0x18", "addiu $sp, $sp, 0x20"), ("subu", "addu"), ("beqz $v0, .Lexit", "beqz $v0, .Lcall"), ("addu $a2, $a2, $v0\n", "addu $a2, $a2, $v1\n")]
D_EDITS = [(".word .Lexit", ".word .Larm24"), (".word .Larm25", ".word .Larm26"), ("dlabel jtbl_80002000", "dlabel other"), (".word .Lindexed\n", ".word .Lx\n"),
           ("dlabel", "glabel dlabel")]


def mk(rng):
    src = common.mutate(rng, SOURCE, S_EDITS, rounds=(0, 0, 0, 1, 1))
    asm = common.mutate(rng, ASM, A_EDITS, rounds=(0, 0, 0, 1, 1))
    return src, asm


def rewrite(rng):
    src, asm = mk(rng)
    data = common.mutate(rng, DATA, D_EDITS, rounds=(0, 0, 0, 0, 1))
    if rng.random() < .05:
        data = ""
    header = rng.choice([""] * 8 + ["void consume(void *);", "extern int data_bank;", "int __m2c_dispatch_x;"])
    if rng.random() < .05:
        src = src.replace("goto ", "jump ")
    return [src, rng.choice(["dispatch"] * 9 + ["other"]), asm, data, header]


def applies(rng):
    return [mk(rng)[1]]


def variants_args(rng):
    src, asm = mk(rng)
    labels = ("Lindexed", "Lexit", *(f"Larm{case}" for case in range(22, 27)))
    addresses = {label: 0x80001000 + index * 4 for index, label in enumerate(labels)}
    for label, address in addresses.items():
        asm = asm.replace(f".{label}:\n", f".{label}:\n/* 0 {address:08X} 00000000 */ ")
    words = [addresses[entry.split()[1][1:]] for entry in DATA.splitlines()[1:]]
    big = rng.random() < .8
    table = b"".join(struct.pack(">I" if big else "<I", word) for word in words)
    if rng.random() < .1:
        table = table[:-4] + struct.pack(">I", 0x80001000)
    if rng.random() < .05:
        table = table[:50]
    sym = "jtbl_80002000" if rng.random() < .93 else "other"
    header = rng.choice([""] * 6 + ["void consume(void *);"])
    return [src, "dispatch", asm, header, rng.random() < .95, sym, table, big]


def python(source, name, asm, header, has_reader, data_symbol, data, big_endian):
    from decomprepair import switch_pointer_calls as m
    reader = (lambda sym, n: data if sym == data_symbol else None) if has_reader else None
    return m.variants(source, name, asm, header, read_data=reader, big_endian=big_endian)


variants_args.python = python
FUNCTIONS = {"switch_pointer_calls.rewrite": rewrite, "switch_pointer_calls.applies": applies, "switch_pointer_calls.variants": variants_args}
