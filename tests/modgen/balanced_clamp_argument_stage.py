"""Generators for balanced_clamp_argument_stage: the module test's two-predicate clamp source and its measured rows, mutated
(bounds, offsets, callee aliases, prototypes, escapes) and with edited rows (dropped, shifted offsets, other registers)."""
from decomprepair.balanced_clamp_argument_stage import variants

from . import common

PREDICATES = '''
    first = 1;
    if (!(axis <= 0.0002f)) {
        first = (unsigned int) 0;
    }
    second = 1;
    if (!(axis >= (-0.0002f))) {
        second = 0;
    }
    if (((second ^ 1) | (first ^ 1)) != 0) record_event();
'''
SOURCE = '''
void func_80000200(void *, void *, f32, f32, s32, s32);
void adjust(char *record, f32 axis)
{
    int first;
    int second;
    int other_first;
    int other_second;
    f32 result;
''' + PREDICATES + PREDICATES.replace('first', 'other_first').replace('second', 'other_second') + '''
    result = axis;
    *((f32 *) (((char *) record) + 0x50)) = result;
    if (result < (-0.2f)) {
        *((f32 *) (((char *) record) + 0x50)) = -0.2f;
    } else if (result > 0.2f) {
        *((f32 *) (((char *) record) + 0x50)) = 0.2f;
    }
    func_80000200(record, record, axis, *((f32 *) (((char *) record) + 0x50)), 0, 1);
}
'''
PREDICATE_ROWS = [
    (' ', 'lui $at, 0x3951', 'lui $at, 0x3951'), (' ', 'ori $at, $at, 0xb717', 'ori $at, $at, 0xb717'), (' ', 'mtc1 $at, $f0', 'mtc1 $at, $f0'),
    (' ', 'nop', 'nop'), (' ', 'c.le.s $f26, $f0', 'c.le.s $f26, $f0'), (' ', 'nop', 'nop'), (' ', 'nop', 'nop'), (' ', 'bc1t .Lfirst', 'bc1t .Lfirst'),
    (' ', 'addiu $v1, $zero, 1', 'addiu $v1, $zero, 1'), (' ', 'move $v1, $zero', 'move $v1, $zero'), (' ', 'lui $at, 0xb951', 'lui $at, 0xb951'),
    (' ', 'ori $at, $at, 0xb717', 'ori $at, $at, 0xb717'), (' ', 'mtc1 $at, $f2', 'mtc1 $at, $f0'), (' ', 'nop', 'nop'),
    (' ', 'c.le.s $f2, $f26', 'c.le.s $f0, $f26'), ('o', 'addiu $v0, $zero, 1', 'nop'), (' ', 'nop', 'nop'), (' ', 'bc1t .Lsecond', 'bc1t .Lsecond'),
    ('o', '', 'addiu $v0, $zero, 1'), ('o', '', 'move $v0, $zero'), ('r', 'xori $v1, $v1, 1', 'xori $v0, $v0, 1'), ('o', 'move $v0, $zero', ''),
    ('r', 'xori $v0, $v0, 1', 'xori $v1, $v1, 1'), ('r', 'or $v0, $v1, $v0', 'or $v0, $v0, $v1'),
]
ARGUMENT_ROWS = [
    (' ', 'bc1tl .Lfinish', 'bc1tl .Lfinish'), (' ', 'swc1 $f6, 0x50($s1)', 'swc1 $f6, 0x50($s1)'), ('<', 'lwc1 $f24, 0x50($s1)', ''),
    (' ', 'lw $a1, 0x30($s1)', 'lw $a1, 0x30($s1)'), ('|', 'mfc1 $a3, $f24', 'lw $a3, 0x50($s1)'), ('o', 'nop', ''),
    (' ', 'jal func_80000100+0x100', 'jal func_80000100+0x100'), (' ', 'move $a0, $s2', 'move $a0, $s2'),
]
ROWS = PREDICATE_ROWS * 2 + ARGUMENT_ROWS
EDITS = [
    ("func_80000200", "func_80000204"), ("func_80000200", "other"), ("f32, f32,", "f32, s32,"), ("f32, f32,", "f32,f32,"), ("f32, f32,", "f32 a, f32 b,"),
    ("0, 1);\n}", "0, 1);\n    observe(result);\n}"), ("record, axis, *((f32 *)", "record, result, *((f32 *)"), ("0x50", "0x54"), ("-0.2f", "-0.3f"),
    ("(-0.2f)", "(-0.3f)"), ("result > 0.2f", "result > 0.3f"), ("int other_first;", "int other_first, spare;"), ("other_first", "first"), ("0.0002f", "0.0003f"),
    ("record_event();", "record_event(&first);"), ("f32 result;", "volatile f32 result;"), ("result = axis;", "result = axis; /* c */"), ("adjust", "step"),
    ("    result = axis;\n", "    int q;\n    result = axis;\n"), ("(f32 *)", "(float *)"), ("else if", "else  if"), ("0, 1)", "0, 1, 2)"), ("record, record,", "record,"),
    ("{\n    int first;", "{\n    int first; int zz;"), ("    int first;\n", "    int second;\n"), ("!= 0)", "== 0)"), ("0.0002f", "0.0002F"),
]
HEADERS = ["", "", "", "", "typedef volatile f32 g;", "#define result r", "#define record_event e", "void func_80000200(void *, void *, f32, f32, s32, s32);", "#include <a.h>"]
ROW_EDITS = [
    lambda r: r[:-8], lambda r: r[22:], lambda r: r[:-1], lambda r: r[:46], lambda r: r[23:],
    lambda r: [(k, a.replace("0x50", "0x54"), b.replace("0x50", "0x54")) for k, a, b in r], lambda r: [(k, a.replace("func_80000100+0x100", "func_80000200"), b.replace("func_80000100+0x100", "func_80000200")) for k, a, b in r],
    lambda r: [(k, a.replace("+0x100", "+0x101"), b.replace("+0x100", "+0x101")) for k, a, b in r], lambda r: [(k, a.replace("+0x100", "+0x99999999999999999999999999999999999"), b.replace("+0x100", "+0x99999999999999999999999999999999999")) for k, a, b in r],
    lambda r: [(k, a.replace("$f24", "$f22"), b) for k, a, b in r[-8:]] and r[:-8] + [(k, a.replace("$f24", "$f22"), b) for k, a, b in r[-8:]],
    lambda r: [(" " if a.startswith("lwc1 $f24") else k, a, b) for k, a, b in r], lambda r: [(k, a, b.replace("lw $a3, 0x50", "lw $a3, 0x54")) for k, a, b in r],
    lambda r: [(k, a.replace("bc1tl", "bc1t"), b.replace("bc1tl", "bc1t")) for k, a, b in r], lambda r: [(k, a, b) for k, a, b in r if a != "nop"],
    lambda r: [(" ", "nop", "nop")] + r, lambda r: [(k, a.replace("0xb951", "0xb952"), b.replace("0xb951", "0xb952")) for k, a, b in r],
    lambda r: [(k, a.replace("swc1 $f6, 0x50", "swc1 $f6, 0x54"), b.replace("swc1 $f6, 0x50", "swc1 $f6, 0x54")) for k, a, b in r],
    lambda r: r[:46] + r[46:] [:4] + r[47:],
]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    rows = list(ROWS)
    for _ in range(rng.choice((0, 0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(r) for r in rng.choice(ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "adjust" if rng.random() < .95 else "step", [list(r) for r in rows], rng.choice(HEADERS)]


def run(source, name, rows, header):
    return variants(source, name, [tuple(r) for r in rows], header=header)


FUNCTIONS = {"balanced_clamp_argument_stage.variants": args}
WRAPPERS = {"balanced_clamp_argument_stage.variants": run}
