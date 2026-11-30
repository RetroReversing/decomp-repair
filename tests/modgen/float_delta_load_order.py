"""Generators for float_delta_load_order: the module test's float-difference source with its measured rows, mutated (offsets, whitespace,
locals, header qualifiers) and with edited rows (swapped order, other registers, other ops, markers)."""
from decomprepair.float_delta_load_order import variants

from . import common

C = common.test_constants("float_delta_load_order")
SOURCE = C["SOURCE"]
ROWS = [
    ("i", "lwc1 $f0, 12($s1)", "lwc1 $f2, 8($s1)"),
    ("i", "lwc1 $f2, 8($s1)", "lwc1 $f0, 12($s1)"),
    (" ", "sub.s $f0, $f0, $f2", "sub.s $f0, $f0, $f2"),
]
EDITS = [
    ("+ 12", "+ 16"), ("+ 8", "+ 12"), ("f32 old;", "float old;"), ("f32 delta;", "int delta;"), ("f32 old;\n", ""), ("0.25f", "2"), ("0.25f", "-0.5F"),
    ("old =", "old  ="), ("(char *)", "(char*)"), ("(f32 *) (", "(f32 *)("), ("record", "other"), ("use(delta);", "use(delta); use(old);"),
    ("    old = ", "    // c\n    old = "), ("    old = ", "    old = *((f32 *) (((char *) record) + 4)); old = "), ("{\n    f32 old;", "{\n    f32 old, spare;"),
    ("delta = (", "delta = ( "), ("- old)", "- delta)"), ("char *record", "char *record, f32 old"), ("{\n", "{\n    x = 1;\n"), ("{\n", "{\n    if (a) {\n"),
    ("    use(delta);", "    use(delta);\n    old = *((f32 *) (((char *) record) + 8));\n    delta = ((*((f32 *) (((char *) record) + 12))) - old) * 0.25f;"),
    ("old = *((f32 *) (((char *) record) + 8));", "old = *((f32 *) (((char *) record) + 8)); /* x */"), ("adjust", "repair_delta_input"),
    ("f32 delta;", "f32 repair_delta_input; f32 delta;"), ("0.25f;", "0.25f; asm(\"nop\");"),
]
ROW_EDITS = [
    lambda r: r[:-1], lambda r: [r[1], r[0], r[2]], lambda r: [(k, a.replace("12", "16"), b) for k, a, b in r],
    lambda r: [(k, a, b.replace("$f2", "$f4")) for k, a, b in r], lambda r: [(" ", a, a) for _, a, _ in r],
    lambda r: r[:2] + [(" ", "add.s $f0, $f0, $f2", "add.s $f0, $f0, $f2")], lambda r: r[:2] + [(" ", "sub.s $f2, $f0, $f2", "sub.s $f2, $f0, $f2")],
    lambda r: [("i", r[0][1], r[0][2]), (" ", r[1][1], r[1][2])] + r[2:], lambda r: [(" ", a, b) for _, a, b in r[:2]] + r[2:],
    lambda r: [(k, a.replace("($s1)", "($s2)"), b) for k, a, b in r[:1]] + r[1:], lambda r: [("x", "nop", "nop")] + r,
    lambda r: r + [("i", "lwc1 $f0, 04($s1)", "lwc1 $f2, 4($s1)")], lambda r: [(k, a.replace("12", "0x0c"), b.replace("12", "0xc")) for k, a, b in r],
    lambda r: [(k, a, b.replace("8", "08")) for k, a, b in r], lambda r: [(k, a.replace("$f0", "$f2"), b) for k, a, b in r],
    lambda r: r[:2] + [(" ", r[2][1], "sub.s $f0, $f0, $f4")], lambda r: [(k, a.replace("12", "8"), b.replace("8", "12")) for k, a, b in r],
    lambda r: [(k, a.replace("8(", "0x8("), b) for k, a, b in r],
]
HEADERS = ["", "", "", "", "typedef volatile float f32;", "#define f32 float", "#define old 1", "#undef delta", "volatile s32 record;", "typedef f32 g;",
           "#define repair_delta_input 1", "extern volatile char record;"]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(r) for r in ROWS]
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(r) for r in rng.choice(ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "adjust" if rng.random() < .97 else "g", [list(r) for r in rows], rng.choice(HEADERS)]


FUNCTIONS = {"float_delta_load_order.variants": args}
WRAPPERS = {"float_delta_load_order.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
