"""Generators for ido_stack_iterators (tests/module_diff.py): the module's own test sources (a scan and a lookup draft) and its
spimdisasm listing (with the encoded loop branch, as the test builds it), mutated in the strides, offsets, names and branch shifts
that the module checks."""
import random

from . import common

C = common.test_constants("ido_stack_iterators")
SCAN, LOOKUP, PREFIX, SCAN_ROWS, LOOKUP_ROWS, SUFFIX = (C[k] for k in ("SCAN", "LOOKUP", "PREFIX", "SCAN_ROWS", "LOOKUP_ROWS", "SUFFIX"))

SRC_EDITS = [("cursor += 0x18;", "cursor += 24;"), ("cursor += 0x18;", "cursor += 0x1C;"), ("0x18);", "0x1C);"), ("sp64", "sp68"), ("sp34", "sp38"), ("0x42", "0x43"), ("0x60", "0x64"), ("copy_name", "other"), ("step", "other"),
             ("begin", "other"), ("read_next", "other"), ("requests", "other"), ("Record *slot", "Row *slot"), ("sp60", "sp5C"), ("sp3C", "sp38"), ("sp30", "sp2C"), ("&(&table)", "&(&other)"), ("loop_3", "loop_4"),
             ("return 4;", "return 5;"), ("return failed;", "return -1;"), ("(*address + i)", "(*address - i)"), ("u8 *out", "s8 *out"), ("s32 key", "u32 key"), ("close_iter", "other"), ("M2C_UNK sp30;", "M2C_UNK sp30; M2C_UNK sp2C;"),
             ("if (sp34 >= 0)", "if (sp34 > 0)"), ("goto block_4;", "goto block_5;")]
ASM_EDITS = [("0x3C", "0x40"), ("0x30", "0x34"), ("0x60", "0x58"), ("0x18", "0x20"), ("0x18", "0x1C"), ("0x42", "0x44"), ("-0x88", "-0x48"), ("-0x88", "-0x108"), ("0x64($sp)", "0x68($sp)"), ("0x34($sp)", "0x38($sp)"),
             ("jal copy_name", "jal other"), ("jal begin", "jal other"), ("jal step", "jal other"), ("or $a1, $s3, $zero", "or $a1, $s4, $zero"), ("%hi(requests)", "%hi(other)"), ("nop\n", ""), ("or $a1, $s1, $zero", "or $a1, $s2, $zero")]
HEADERS = ["", "", "", "extern int sp64;", "extern int sp34;", "typedef int sp64;"]


def listing(rows, shift):
    pc = 0x80400000
    ops = [row for row in (PREFIX + rows + SUFFIX).splitlines() if row]
    entry = ops.index("jal begin") if "jal begin" in ops else 0
    out = []
    for i, row in enumerate(ops):
        word = 0
        if "{target}" in row:
            word = 0x55600000 | ((entry + shift - i - 1) & 0xFFFF)
            row = row.format(target=f".L{pc + 4 * entry:08X}")
        out.append(f"/* {4 * i:04X} {pc + 4 * i:08X} {word:08X} */ {row}")
    return out


def case(rng):
    scan = rng.random() < .5
    src = common.mutate(rng, SCAN if scan else LOOKUP, SRC_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    rows = SCAN_ROWS if scan else LOOKUP_ROWS
    rows = common.mutate(rng, rows, ASM_EDITS, rounds=(0, 0, 0, 0, 1))
    full = PREFIX + rows + SUFFIX
    if rng.random() < .25:
        full = common.mutate(rng, full, ASM_EDITS, rounds=(1,))
    shift = rng.choice([0] * 12 + [1, -1])
    lines = listing(rows, shift)
    if full != PREFIX + rows + SUFFIX:
        # an edit in the prefix/suffix: rebuild with the edited text
        pc = 0x80400000
        ops = [r for r in full.splitlines() if r]
        entry = ops.index("jal begin") if "jal begin" in ops else 0
        lines = []
        for i, row in enumerate(ops):
            word = 0
            if "{target}" in row:
                word = 0x55600000 | ((entry + shift - i - 1) & 0xFFFF)
                row = row.format(target=f".L{pc + 4 * entry:08X}")
            lines.append(f"/* {4 * i:04X} {pc + 4 * i:08X} {word:08X} */ {row}")
    if rng.random() < .03 and lines:
        lines.pop(rng.randrange(len(lines)))
    return src, "f" if rng.random() < .97 else "g", "\n".join(lines), rng.choice(HEADERS)


def applies_args(rng):
    return [case(rng)[2]]


FUNCTIONS = {"ido_stack_iterators.rewrite": case, "ido_stack_iterators.applies": applies_args}
