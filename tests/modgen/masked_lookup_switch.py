"""Generators for masked_lookup_switch: the masked-index lookup function of the module's own test, edited, with MIPS rows."""
from . import common

SOURCE = common.test_constants("masked_lookup_switch")["SOURCE"]
EDITS = [("goto read_entry;", "goto read_table;"), ("table = last;", "touch(); table = last;"), ("0x6000", "0x5000"), ("slot < 32U", "slot < 64U"),
         ("slot < 4U", "slot < 0x10"), ("* 12", "* 8"), ("lookup(3, table)", "lookup(0x1000, table)"), ("lookup(3, table)", "lookup(40, table)"),
         ("s32 scratch", "s32 other"), ("slot < 8U", "slot < 2U"), ("missing:", "gone:"), ("goto missing;", "goto gone;"),
         ("table = scratch;", "table = scratch; // c"), ("category == 0x4000", "category == 0x4001"), ("category == 0x7000", "category == 0x8000"),
         ("(first != 0)", "(first != 1)"), ("& 0xFFFF", "& 0xFFF"), ("slot < 8U) {\n        table = last;", "slot < 8U) {\n        table = last; go();"),
         ("(slot < 32U) && (first != 0)", "slot < 32U"), ("goto missing;\n    }\n    slot", "goto missing;\n    }\n    label_x: slot"),
         ("category == 0x4000", "category == 0x4000 || category == 0x5000"), ("void *lookup", "void *lookup2"), ("0xFFF;", "0xFFFU;")]


def rows(rng):
    lead = [' ', 'addiu $sp, $sp, -0x18', 'addiu $sp, $sp, -0x18']
    out = [(' ', 'addiu $sp, $sp, -0x18', 'addiu $sp, $sp, -0x18'), ('r', 'andi $v1, $a0, 0xfff', 'andi $a2, $a0, 0xfff'),
           (' ', 'andi $a0, $a0, 0xf000', 'andi $a0, $a0, 0xf000')]
    n = rng.choice([117] * 12 + [50, 120, 200])
    out += [(' ', 'nop', 'nop')] * n
    if rng.random() < .05:
        out[2] = (' ', 'andi $a0, $a0, 0xf0', '')
    if rng.random() < .05:
        out = [(' ', l, r) for _, l, r in out]
    return out


def candidate(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .05:
        src = common.c_text(rng, 8) + src
    name = rng.choice(["lookup"] * 12 + ["missing", "lookup2"])
    header = rng.choice([""] * 6 + ["void *lookup(s32, s32);", "int x;"])
    return [src, name, header, rows(rng)]


FUNCTIONS = {"masked_lookup_switch.candidate": candidate}
