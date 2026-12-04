"""Generators for conditional_smoothing_gain: the module tests' sources (a two-branch gain feeding a blend, a saved-holder donor, an earlier
capture split) with their measured rows, mutated (literals, offsets, registers, scopes, macros, extra sites) and with edited rows."""
from decomprepair import conditional_smoothing_gain as csg

from . import common

SOURCE = common.test_constants("conditional_smoothing_gain")["SOURCE"]

DEMAND = [
    'lui $at, 0x3e80', 'ori $at, $at, 0', 'mtc1 $at, $f24', 'j .Lblend', 'nop',
    'lui $at, 0x3f00', 'ori $at, $at, 0', 'mtc1 $at, $f24', 'lwc1 $f0, 0x18($s0)', 'sub.s $f2, $f26, $f0',
    'mul.s $f2, $f2, $f24', 'add.s $f12, $f2, $f0',
]
DEMAND = [('r' if '$f24' in op else ' ', op, op.replace('$f24', '$f20')) for op in DEMAND]
DONOR = [(' ', op, op) for op in [
    'addiu $a1, $zero, 2', 'jal sample', 'addiu $a2, $zero, 3', 'lui $at, 0x3f40', 'ori $at, $at, 0', 'mtc1 $at, $f2', 'nop',
    'mul.s $f24, $f0, $f2', *(['nop'] * 10)]]
ROWS = DEMAND + DONOR

CAPTURE_SOURCE = SOURCE.replace('    f32 holder;', '''\
    typedef struct { f32 value; } LocalRecord;
    f32 holder;
    f32 snapshot;
    f32 scaled;''').replace('    if (mode) {', '''\
    gain = magnitude(axis);
    if (probe(record)) {
        snapshot = *((f32 *) (((char *) record) + 0x24));
        notify(record);
        *((f32 *) (((char *) record) + 0x24)) = snapshot;
    } else {
        scaled = gain * 5.0f;
        report(scaled);
    }
    if (mode) {''')
CAPTURE_ROWS = [
    (' ', 'jal magnitude', 'jal magnitude'), (' ', 'nop', 'nop'), ('r', 'mov.s $f24, $f0', 'mov.s $f20, $f0'),
    (' ', 'lwc1 $f20, 0x24($s0)', 'lwc1 $f20, 0x24($s0)'), (' ', 'jal notify', 'jal notify'), (' ', 'nop', 'nop'),
    (' ', 'swc1 $f20, 0x24($s0)', 'swc1 $f20, 0x24($s0)'),
]
_start, _end = SOURCE.index('    if (mode)'), SOURCE.index('    holder = sample(')
TWO_SOURCE = (SOURCE[:_end] + SOURCE[_start:_end].replace('gain', 'other') + SOURCE[_end:]).replace('    f32 gain;', '    f32 gain;\n    f32 other;')

EDITS = [
    ("0.25f", "0.125f"), ("0x18", "0x20"), ("        gain = 0.5f;", "        gain = axis;"), ("report(next);", "report(next, gain);"), ("report(next);", "report(next, holder);"),
    ("    if (mode) {\n        gain = 0.25f;", "    if (mode) {\n        gain = 0.25f;\n        if (mode == 2) goto other;"), ("0.75f", "0.5f"), ("0.5f;\n    }", "0.5f;\n    }\n    gain = 1.0f;"),
    ("f32 holder;", "volatile f32 holder;"), ("f32 holder;", "int holder;"), ("f32 gain;", "f32 gain, extra;"), ("void update", "#define gain g\nvoid update"), ("void update", "typedef double f32;\nvoid update"),
    ("void update", "#define holder h\nvoid update"), ("sample(port, 2, 3)", "sample(port, 4, 5)"), ("sample(port, 2, 3)", "other(port, 2, 3)"), ("current;\n    report", "current;\n    report"),
    ("* gain)", "* gain * 2.0f)"), ("(axis - current)", "(axis - gain)"), ("    report(holder);", "    report(holder, gain);"), ("f32 current;", "f32 current = 0.0f;"),
    ("    current =", "    held = 1.0f;\n    current ="), ("        gain = 0.25f;", "        gain = 0.25f;\n        use(gain);"), ("0.5f;", "0.5f; label: use0();"),
    ("char *record", "char *record, f32 held"), ("(((char *) record) + 0x18)", "(((char *) record) + 0x018)"), ("(((char *) record) + 0x18)", "(*(f32 *) record)"),
    ("    f32 holder;", "    f32 holder;\n    f32 holder2;"), ("report(next);", "report(next);\n    next = 0.0f;"), ("0.25f", "1e40f"), ("0.5f", "0.5"),
]
CAPTURE_EDITS = [
    ("    gain = magnitude(axis);", "    if (mode) gain = magnitude(axis);"), ("    if (probe(record)) {", "    if (probe(record)) {\n        report(snapshot);"),
    ("        scaled = gain *", "        snapshot = axis;\n        scaled = gain *"), ("        scaled = gain *", "        report(gain);\n        scaled = gain *"),
    ("record) + 0x24)) = snapshot;", "record) + 0x28)) = snapshot;"), ("gain * 5.0f", "gain * 6.0f"), ("magnitude(axis)", "magnitude(axis, 1)"), ("snapshot = *", "snapshot = 1.0f + *"),
    ("        notify(record);", "        notify(record);\n        notify(record);"), ("f32 scaled;", "f32 scaled;\n    f32 snapshot2;"), ("report(scaled);", "report(scaled, gain);"),
    ("f32 snapshot;", "f32 snapshot, spare;"), ("void update", "#define snapshot s\nvoid update"),
]

ROW_EDITS = [
    lambda r: r[:12], lambda r: r[12:], lambda r: r[1:], lambda r: r[:-1], lambda r: r + r, lambda r: r[:12] + r,
    lambda r: [(k, a.replace("0x3e80", "0x3e00"), b.replace("0x3e80", "0x3e00")) for k, a, b in r],
    lambda r: [(k, a.replace("0x18($s0)", "0x20($s0)"), b.replace("0x18($s0)", "0x20($s0)")) for k, a, b in r],
    lambda r: [(k, a.replace("$f20", "$f22"), b.replace("$f20", "$f22")) for k, a, b in r],
    lambda r: [(k, a, b.replace("$f20", "$f24")) for k, a, b in r], lambda r: [(k, a.replace("mul.s $f2, $f2, $f24", "mul.s $f2, $f2, $f26"), b) for k, a, b in r],
    lambda r: [(k, a.replace("$a1, $zero, 2", "move $a1, $zero"), b.replace("$a1, $zero, 2", "move $a1, $zero")) for k, a, b in r],
    lambda r: [(k, a.replace("0x3f40", "0x3f00"), b.replace("0x3f40", "0x3f00")) for k, a, b in r], lambda r: [(k, a.replace("jal sample", "jal other"), b) for k, a, b in r],
    lambda r: [(k, a.replace("sub.s", "add.s"), b) for k, a, b in r], lambda r: [(k, a.replace("0x3e80", "0xzz"), b) for k, a, b in r],
    lambda r: [(k, a.replace("0x18($s0)", "0x"), b) for k, a, b in r], lambda r: [(" ", a, a) for _, a, _ in r],
    lambda r: [(k, a.replace("mul.s $f24, $f0, $f2", "mul.s $f22, $f0, $f2"), b) for k, a, b in r],
    lambda r: [(k, a.replace("swc1", "lwc1"), b) for k, a, b in r], lambda r: [(k, "", b) for k, a, b in r[:2]] + list(r[2:]),
    lambda r: [(k, a.replace("0x24($s0)", "0x28($s0)"), b.replace("0x24($s0)", "0x28($s0)")) for k, a, b in r],
    lambda r: [(k, a.replace("mov.s $f24, $f0", "mov.s $f22, $f0"), b) for k, a, b in r],
]
HEADERS = ["", "", "", "", "#define holder h", "typedef volatile f32 x;", "#define report r", "#define gain g"]


def args(rng):
    r = rng.random()
    if r < .45:
        base, edits, rows = CAPTURE_SOURCE, EDITS + CAPTURE_EDITS, CAPTURE_ROWS + ROWS
    elif r < .55:
        base, edits, rows = TWO_SOURCE, EDITS, DEMAND * 2 + DONOR
    else:
        base, edits, rows = SOURCE, EDITS, ROWS
    src = common.mutate(rng, base, edits, rounds=(0, 0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(x) for x in rows]
    for _ in range(rng.choice((0, 0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(x) for x in rng.choice(ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "update" if rng.random() < .95 else "g", [list(x) for x in rows], rng.choice(HEADERS)]


def _variants(source, name, rows, header):
    return csg.variants(source, name, rows, header=header)


FUNCTIONS = {"conditional_smoothing_gain.variants": args}
WRAPPERS = {"conditional_smoothing_gain.variants": _variants}
