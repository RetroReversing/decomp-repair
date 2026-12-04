"""Generators for measured_kmc_carriers (tests/module_diff.py): the module's own test cases (the seven families' draft sources, target
assembly and the diff rows that show the change) rebuilt and mutated in the numbers, names, rows and extra context the families check."""
import importlib.util
import random
from pathlib import Path

from . import common

_spec = importlib.util.spec_from_file_location("_carrier_tests", Path(__file__).resolve().parent.parent / "test_measured_kmc_carriers.py")
_tests = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_tests)
CASES = _tests.CASES
rows = _tests.rows

SRC_EDITS = [("u16 narrow", "u16 narrow2"), ("cursor += 20", "cursor += 24"), ("(s8) narrow", "(s8) other"), ("dst += 1", "dst += 2"), ("sp24 = 0", "sp24 = 1"), ("lock(token, root)", "unlock(token, root)"), ("8.0f - value", "8.0f + value"),
             ("M2C_FIELD(entry, s32 *, 4)", "M2C_FIELD(entry, s32 *, 8)"), ("u16 *, 0", "u16 *, 2"), ("while (i < count)", "while (i <= count)"), ("sp20", "sp21"), ("&sp20", "&sp24"), ("root", "other"), ("extern void *root;", ""),
             ("s32 token;", "s32 token; s32 more;"), ("M2C_FIELD(item, s32 *, 4)", "M2C_FIELD(item, s32 *, 8)"), ("12) != M2C", "16) != M2C"), ("f(", "g("), ("void f(void *data, s32 unused, void *ctx)", "void f(void *data, s32 unused, void *ctx, s32 x)"),
             ("(*M2C_FIELD(ctx, s32 **, 8) < 3)", "(*M2C_FIELD(ctx, s32 **, 8) < 4)"), ("count > zero", "count >= zero"), ("0.2f", "0.3f"), ("result &= -", "result |= -")]
ROW_EDITS = [("lhu $a1, ($a0)", "lhu $a2, ($a0)"), ("12($a3)", "16($a3)"), ("addiu $a3, $a3, 20", "addiu $a3, $a3, 24"), ("lw $a0, 4($a0)", "lw $a0, 8($a0)"), ("sb $zero, 36($sp)", "sb $zero, 37($sp)"), ("addiu $a0, $sp, 32", "addiu $a0, $sp, 36"),
             ("lui $a1, %hi(root)", "lui $a1, %hi(other)"), ("lwc1 $f4, 12($v1)", "lwc1 $f4, 16($v1)"), ("sub.s $f0, $f0, $f4", "sub.s $f0, $f2, $f4"), ("jal fetch", "jal other"), ("jal format", "jal other"), ("bnez $v0, 12", "bnez $v0, 16"),
             ("addiu $sp, $sp, -8", "addiu $sp, $sp, -16"), ("sll $v0, $v1, 1", "sll $v0, $v1, 2"), ("move $a1, $zero", "move $a1, $v0"), ("negu $v0, $v0", "neg $v0, $v0"), ("lw $v1, 4($a1)", "lw $v1, 8($a1)")]
CHANGE_EXTRA = [{"": "move $t0, $v0"}, {"": "move $t0, $v1"}, {"": "andi $v1, $a3, 65535"}, {"": "andi $v1, $a3, 255"}, {"jr $ra": "", "": "jr $ra"}, {"jr $ra": ""}, {"": "jr $ra"}]
HEADERS = ["", "", "", "#define __repair_text output", "extern void *root;", "int __repair_count;", "int __repair_word;", "int __repair_record;"]


def indexed_case(rng):
    names = rng.sample(["low", "high", "top", "bottom", "mid", "base"], 4)
    fields = rng.choice([(4, 8, 12, 16)] * 5 + [(4, 8, 12, 20)])
    stride = rng.choice([24] * 6 + [20])
    source = ''.join(f'extern M2C_UNK {symbol};\n' for symbol in names if rng.random() < .97)
    source += 'void f(void *item) {\n    s32 offset;\n    offset = i * %d;\n' % stride
    source += ''.join(f'    *(&{symbol} + offset) = M2C_FIELD(item, s32 *, {field});\n' for symbol, field in zip(names, fields))
    source += '}\n'
    code = '''lui $v1, %hi(i)
lw $v1, %lo(i)($v1)
lw $a1, 4($a0)
sll $v0, $v1, 1
addu $v0, $v0, $v1
sll $v0, $v0, 3
'''
    for idx, (symbol, field) in enumerate(zip(names, fields)):
        if idx:
            code += f'lw $v1, {field}($a0)\n'
        code += f'lui $at, %hi({symbol})\naddu $at, $at, $v0\n'
        if idx == 3:
            code += 'jr $ra\n'
        code += f'sw {"$a1" if not idx else "$v1"}, %lo({symbol})($at)\n'
    last = f'sw $v1, %lo({names[3]})($at)'
    changes = {'sll $v0, $v0, 3': 'sll $v0, $v0, 5', last: 'nop', '': last}
    if rng.random() < .1:
        changes.pop("sll $v0, $v0, 3")
    return source, code, changes


def case(rng):
    k = rng.randrange(8)
    if k == 7:
        source, code, changes = indexed_case(rng)
    else:
        family, source, code, changes, _, near = CASES[k % len(CASES)]
        changes = dict(changes)
        if rng.random() < .08:
            changes.update(rng.choice(CHANGE_EXTRA))
    if rng.random() < .35:
        source = common.mutate(rng, source, SRC_EDITS, rounds=(1,))
    if rng.random() < .3:
        code = common.mutate(rng, code, ROW_EDITS, rounds=(1, 2))
    diff = rows(code, changes)
    if k == 3 or (k == 7 and False):
        diff.append(('>', '', 'lw $a1, %lo(root)($a1)'))
    if rng.random() < .1:
        diff = [r for r in diff if rng.random() > .1]
    if rng.random() < .05:
        diff = diff + [("r", "nop", "")] * rng.randint(1, 60)
    if rng.random() < .05:
        diff = diff[: rng.randint(0, len(diff))]
    return [source, "f" if rng.random() < .97 else "g", rng.choice(HEADERS), [list(r) for r in diff]]


FUNCTIONS = {"measured_kmc_carriers.variants": case}
