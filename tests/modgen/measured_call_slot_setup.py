"""Generators for measured_call_slot_setup (tests/module_diff.py): the header, source, rows and symbol addresses of
tests/test_measured_call_slot_setup.py with the draft's store orders and omitted-argument spelling, and mutations on every guard.
`resolve` is a dict (WRAPPERS passes its `.get`)."""
from decomprepair.measured_call_slot_setup import variants as _variants

from .common import mutate, test_constants

_C = test_constants("measured_call_slot_setup")
HEADER, SOURCE = _C["HEADER"], _C["SOURCE"]
OPS = ['lui $a3, %hi(slot)', 'addiu $a3, $a3, %lo(slot)', 'addiu $a2, $zero, 1', 'lui $at, %hi(owner_slot)', 'sw $a0, %lo(owner_slot)($at)',
       'sw $a1, ($a3)', 'lui $at, %hi(flag)', 'sb $v0, %lo(flag)($at)', 'sw $a2, 8($a0)', 'lbu $v0, 20($a1)', 'beqz $v0, 80', 'move $a1, $zero',
       'sw $a2, 8($a0)', 'jal submit', 'nop']
SWAPPED = ("    M2C_FIELD(&state, void **, 16) = owner;\n    M2C_FIELD(&state, void **, 12) = item;\n    M2C_FIELD(&state, s8 *, 20) = 1;",
           "    M2C_FIELD(&state, void **, 12) = item;\n    M2C_FIELD(&state, void **, 16) = owner;\n    M2C_FIELD(&state, s8 *, 20) = 1;")
SRC_EDITS = [
    SWAPPED, ("submit(0, 1, (char *)&state + 12)", "submit(owner, 0, 1, (char *)&state + 12)"), ("submit(0, 1,", "submit(0, 2,"), ("result = 0;", "side_effect(); result = 0;"),
    ("M2C_UNK submit(M2C_UNK, M2C_UNK, void *);\n", ""), ("extern M2C_UNK state;", "extern s8 state;"), ("20)", "21)"), (", 8) = 1", ", 9) = 1"), ("12", "13"),
    ("s32 result;", "s32 result; s32 item2;"), ("void *item", "void *owner2"), ("/* */", ""), ("    return", "    // c\n    return"), ("#define", "#undef M2C_FIELD\n#define"),
]
HEADER_EDITS = [("signed int", "volatile int"), ("\n", "\nvoid submit(int);\n"), ("typedef signed char s8;", "typedef char s8;"), ("typedef unsigned char u8;", ""),
                ("s32", "owner"), ("typedef", "#define item 1\ntypedef")]
ROW_EDITS = [("slot)", "slotx)"), ("lbu $v0, 20($a1)", "lbu $v0, 21($a1)"), ("jal submit", "jal other"), ("move $a1, $zero", "move $a1, $a2"), ("sw $a2, 8($a0)", "sw $a2, 12($a0)")]


def args(rng):
    source = mutate(rng, SOURCE, SRC_EDITS, rounds=(0,) * 5 + (1, 1, 2))
    header = mutate(rng, HEADER, HEADER_EDITS, rounds=(0,) * 6 + (1,))
    ops = list(OPS)
    if rng.random() < .25:
        ops = mutate(rng, "\n".join(ops), ROW_EDITS, rounds=(1, 1, 2)).split("\n")
    if rng.random() < .1:
        ops.insert(rng.randint(0, len(ops)), rng.choice(["lw $a0, 0($a0)", "jal other", "addu $a0, $a1, $a2", "sw $a0, 4($a1)", "beq $a0, $a1, 3"]))
    rows = [('r', op, '') for op in ops]
    if rng.random() < .05:
        rows = rows[:-1]
    flags = rng.choice([["-mgp32"], ["-mgp32"], ["-mabi=32"], ["-mabi=64"], ["-O2"], [], None, ["-mgp32", "-m64"]])
    resolve = {"state": 0x1000, "slot": 0x100c, "owner_slot": 0x1010, "flag": 0x1014}
    k = rng.random()
    if k < .1:
        resolve["slot"] = 0x1008
    elif k < .15:
        resolve.pop(rng.choice(list(resolve)))
    elif k < .2:
        resolve = None
    elif k < .22:
        resolve = {}
    return [source, "f" if rng.random() < .97 else "nope", header, rows, flags, resolve]


def _run(source, name, header, rows, flags, resolve):
    return _variants(source, name, header, rows, flags, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_call_slot_setup.variants": args}
WRAPPERS = {"measured_call_slot_setup.variants": _run}
