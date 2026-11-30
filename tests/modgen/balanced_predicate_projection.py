"""Generators for balanced_predicate_projection: three scenarios (the module test's predicate-stage projection source with its
rows, the carried-zero global subtraction, and an adjacent matched/immediate-zero projection pair), each mutated in source and
rows, with union-zero and goto variants."""
from decomprepair.balanced_predicate_projection import variants

from . import balanced_float_predicate_return as predicate
from . import common

MAIN = '''
void adjust(void *record, float angle, int bypass)
{
    float phase;
    float vertical;
    int upper;
    int lower;
    vertical = 0.0f;
    phase = *((f32 *) (((char *) record) + 8));
    upper = 1;
    if (!(phase <= 0.0002f)) {
        upper = 0;
    }
    lower = 1;
    if (!(phase >= (-0.0002f))) {
        lower = 0;
    }
    if (((lower ^ 1) | (upper ^ 1)) != 0) {
        mark(record);
    }
    project:
    vertical = 0.0f + (phase * cosine(angle));
    report(vertical);
}
'''
EARLY = [('r', 'lwc1 $f26, 8($s1)', 'lwc1 $f20, 8($s1)')] + [tuple(r) for r in predicate.ROWS[:24]]
LATE = [
    (' ', 'beqz $v0, .Lprojection', 'beqz $v0, .Lprojection'), (' ', 'nop', 'nop'), (' ', 'jal cosine', 'jal cosine'), (' ', 'nop', 'nop'),
    ('r', 'mul.s $f0, $f26, $f0', 'mul.s $f0, $f20, $f0'), ('<', 'mtc1 $s6, $f16', ''), (' ', 'nop', 'nop'),
    ('r', 'add.s $f16, $f16, $f0', 'add.s $f0, $f0, $f24'), ('r', 'mfc1 $s6, $f16', 'mfc1 $s6, $f0'),
]
MAIN_ROWS = EARLY + LATE
MAIN_EDITS = [
    ("vertical = 0.0f;\n    phase", "vertical = -0.0f;\n    phase"), ("    vertical = 0.0f;\n", "    if (bypass) goto project;\n    vertical = 0.0f;\n"),
    ("    project:", "    if (bypass) vertical = 1.0f;\n    project:"), ("report(vertical);", "report(vertical);\n    if (bypass) goto project;"),
    ("mark(record);", "mark(&vertical);"), ("cosine(angle)", "sine(angle)"), ("+ 8)", "+ 12)"), ("0.0002f", "0.0003f"), ("phase * cosine", "angle * cosine"),
    ("    vertical = 0.0f;\n", "    union { u32 bits; f32 number; } zero;\n    zero.bits = (u32)record & ~(u32)record;\n    vertical = zero.number;\n"),
    ("    vertical = 0.0f;\n", "    union { u32 bits; f32 number; } zero;\n    zero.bits = 0;\n    vertical = zero.number;\n"),
    ("    vertical = 0.0f;\n", "    union { u32 bits; f32 number; } zero;\n    zero.bits = (u32)angle & ~(u32)angle;\n    vertical = zero.number;\n"),
    ("    vertical = 0.0f;\n", "    union { u32 bits; f32 number; } zero;\n    zero.bits = (u32)record & ~(u32)record;\n    hook(&zero);\n    vertical = zero.number;\n"),
    ("void *record", "void *volatile record"), ("void *record", "char *record"), ("void *record", "int *record"), ("float vertical;", "volatile float vertical;"),
    ("0.0f + (", "0.0F + ("), ("(lower ^ 1) | (upper ^ 1)", "(upper ^ 1) | (lower ^ 1)"), ("!= 0)", "== 0)"), ("adjust", "step"),
    ("{\n", "{\n    int q;\n"), ("report(vertical);", "report(vertical, phase);"), ("*((f32 *)", "*((float *)"), ("    float phase;\n", "    float phase;\n    float spare;\n"),
]
SUBTRACT_SOURCE = '''
extern f32 lift;
void adjust(void *record, int bypass)
{
    f32 vertical;
    union { u32 bits; f32 number; } zero;
    zero.bits = (u32)record & ~(u32)record;
    vertical = zero.number;
    vertical = zero.number - lift;
    report(vertical);
}
'''
SUBTRACT_ROWS = [
    (' ', 'lui $at, %hi(lift)', 'lui $at, %hi(lift)'), (' ', 'lwc1 $f0, %lo(lift)($at)', 'lwc1 $f0, %lo(lift)($at)'),
    ('r', 'mtc1 $s6, $f16', 'mtc1 $fp, $f16'), (' ', 'nop', 'nop'), ('r', 'sub.s $f16, $f16, $f0', 'sub.s $f0, $f16, $f0'),
    ('r', 'mfc1 $s6, $f16', 'mfc1 $s6, $f0'),
]
SUB_EDITS = [
    ("zero.number", "0.0f"), ("vertical = zero.number;", "vertical = 1.0f;"), ("    vertical = zero.number - lift;", "    if (bypass) zero.bits = 1;\n    vertical = zero.number - lift;"),
    ("    vertical = zero.number;", "    if (!bypass) vertical = zero.number;"), ("- lift;", "- weight;"), ("extern f32 lift;", "extern float lift;"), ("extern f32 lift;", ""),
    ("extern f32 lift;", "extern const f32 lift;"), ("(u32)record & ~(u32)record", "0"), ("(u32)record & ~(u32)record", "(u32)bypass & ~(u32)bypass"),
    ("void *record", "void *volatile record"), ("f32 vertical;", "volatile f32 vertical;"), ("zero.bits = (u32)record & ~(u32)record;", "zero.bits = 0u;"),
    ("report(vertical);", "report(&zero);"), ("vertical = zero.number;\n", "vertical = zero.number;\n    vertical = zero.number - lift;\n"),
    ("    vertical = zero.number - lift;", "    vertical = 0.0f - lift;"), ("    vertical = zero.number - lift;", "    vertical = zero.number -  lift;"),
]
ADJ_SOURCE = '''
void adjust(void *record, float angle)
{
    float first;
    float second;
    float phase;
    phase = *((f32 *) (((char *) record) + 8));
    first = 0.0f;
    second = 0.0f;
    first += (phase * first_call(angle));
    second = 0.0f + (phase * second_call(angle));
    report(first, second);
}
'''
ADJ_ROWS = [
    (' ', 'jal first_call', 'jal first_call'), (' ', 'nop', 'nop'), (' ', 'mul.s $f0, $f2, $f0', 'mul.s $f0, $f2, $f0'),
    (' ', 'mtc1 $s6, $f16', 'mtc1 $s6, $f16'), (' ', 'nop', 'nop'), (' ', 'add.s $f16, $f16, $f0', 'add.s $f16, $f16, $f0'),
    (' ', 'mfc1 $s6, $f16', 'mfc1 $s6, $f16'),
    (' ', 'jal second_call', 'jal second_call'), (' ', 'nop', 'nop'), (' ', 'mul.s $f0, $f2, $f0', 'mul.s $f0, $f2, $f0'),
    ('r', 'mtc1 $s7, $f18', 'mtc1 $zero, $f4'), (' ', 'nop', 'nop'), ('r', 'add.s $f18, $f18, $f0', 'add.s $f0, $f0, $f4'),
    ('r', 'mfc1 $s7, $f18', 'mfc1 $s7, $f0'),
]
ADJ_EDITS = [
    ("first_call", "other_call"), ("second_call", "first_call"), ("phase * second_call", "angle * second_call"), ("second = 0.0f + (", "first = 0.0f + ("),
    ("    first = 0.0f;\n", "    first = 0.0f;\n    use(first);\n"), ("    second = 0.0f;\n", "    second = 1.0f;\n"), ("    second = 0.0f;\n", ""),
    ("first += (phase * first_call(angle));\n", "first += (phase * first_call(angle));\n    x = 1;\n"), ("second = 0.0f + (phase * second_call(angle))", "second = 0.0f + (phase * second_call(angle)) + second"),
    ("float second;", "volatile float second;"), ("float first;", "int first;"), ("{\n", "{\n    #define phase p\n"), ("report(first, second);", "report(&second);"),
    ("    second = 0.0f;\n", "    if (angle) second = 0.0f;\n"), ("    second = 0.0f;\n", "    second = 0.0F;\n"), ("first += (", "first +=  ("),
    ("    second = 0.0f;\n", "    union { u32 bits; f32 number; } z;\n    z.bits = 0;\n    second = z.number;\n"),
]
HEADERS = ["", "", "", "", "", "typedef volatile f32 g;", "#define cosine c", "#define mark(x) x", "#define lift 1", "#include <a.h>", "#define first_call(x) (x)"]
GEN = [
    (MAIN, MAIN_EDITS, MAIN_ROWS, "adjust"),
    (SUBTRACT_SOURCE, SUB_EDITS, SUBTRACT_ROWS, "adjust"),
    (ADJ_SOURCE, ADJ_EDITS, ADJ_ROWS, "adjust"),
]


def reg(a, b):
    return lambda r: [(k, x.replace(a, b), y.replace(a, b)) for k, x, y in r]


def left(a, b):
    return lambda r: [(k, x.replace(a, b), y) for k, x, y in r]


def right(a, b):
    return lambda r: [(k, x, y.replace(a, b)) for k, x, y in r]


ROW_EDITS = [
    lambda r: r[1:], lambda r: r[:-1], lambda r: r[:-2], lambda r: r[2:], lambda r: [(" ", "nop", "nop")] + r, lambda r: r[1:] + r[:1],
    lambda r: [(k, x, y) for k, x, y in r if x != "nop"], lambda r: r[:3] + r[4:], lambda r: r[:5] + r[6:], lambda r: r[::-1],
    reg("cosine", "other"), reg("$f26", "$f24"), reg("8($s1)", "12($s1)"), reg("0x3951", "0x3952"), reg("lift", "other"), reg("$s6", "$s5"), reg("$s7", "$s6"),
    left("$s7", "$fp"), left("$s6", "$fp"), right("$f4", "$f6"), right("mtc1 $zero", "mtc1 $s1"), right("$f0, $f0, $f4", "$f4, $f4, $f0"), right("mfc1 $s7, $f0", "mfc1 $s6, $f0"),
    right("$f16, $f16", "$f16, $f18"), right("mul.s $f0, $f20", "mul.s $f0, $f22"), left("add.s $f16, $f16, $f0", "add.s $f16, $f18, $f0"), right("$f24", "$f12"),
    left("first_call", "second_call"), reg("0xb951", "0xb952"), reg("sub.s", "add.s"), left("$f0, %lo(lift)", "$f2, %lo(lift)"),
    lambda r: [(k, x.replace("8($s1)", "0x99999999999999999999999999999999999($s1)"), y.replace("8($s1)", "0x99999999999999999999999999999999999($s1)")) for k, x, y in r],
    lambda r: [(" " if x.startswith("jal") else k, x, y) for k, x, y in r],
]


def args(rng):
    src, edits, rows, name = rng.choice(GEN)
    src = common.mutate(rng, src, edits, rounds=(0, 0, 0, 1, 1, 2))
    rows = list(rows)
    for _ in range(rng.choice((0, 0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(r) for r in rng.choice(ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, name if rng.random() < .95 else "step", [list(r) for r in rows], rng.choice(HEADERS)]


def run(source, name, rows, header):
    return variants(source, name, [tuple(r) for r in rows], header=header)


FUNCTIONS = {"balanced_predicate_projection.variants": args}
WRAPPERS = {"balanced_predicate_projection.variants": run}
