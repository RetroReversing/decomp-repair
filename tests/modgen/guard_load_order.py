"""Generators for guard_load_order: the module's own comma-guard source with its measured-load `rows` (kind, target, candidate), and
mutations of the source (helper, slot, record and array declarations, macros in the header, qualifiers) and of the rows (offsets,
order, missing loads)."""
from . import common

C = common.test_constants("guard_load_order")
SOURCE = C["SOURCE"]
ROWS = [
    ("o", "", "lwc1 $f0, 0x34($v0)"),
    ("r", "lw $v1, 0x68($s7)", "lw $v0, 0x68($s7)"),
    ("o", "lwc1 $f0, 0x34($v0)", ""),
    ("r", "lb $v1, 0xe($v1)", "lb $v1, 0xe($v0)"),
]
EDITS = [
    ("&& ((", "&& opaque(("), ("ready(record))))", "ready(record)))"), ("return *addr;", "log(); return *addr;"), ("slot_for(base)", "slot_for(&record)"),
    ("if (active() &&", "if ("), ("if (active() &&", "if (active() ||"), ("0x68", "0x6C"), ("0x34", "0x30"), ("0xE", "0x10"), ("f32 vector[3];", "f32 vector[2];"),
    ("void **slot;", "void *slot;"), ("void *record;", "s32 record;"), ("static void *load(void **addr)", "static int load(void **addr)"), ("(&table)", "(&other)"),
    ("vector[0] = ", "vector[1] = "), ("vector[2] = 0", "vector[2] = 1"), ("void *base", "int base"), ("sink(vector);", "sink(vector); sink(vector[0]);"),
    ("    f32 vector[3];\n", "    f32 vector[3];\n    vector[0] = 1;\n"), ("slot, 0x38", "slot, 0x38"), ("__asm__", "__asm__"), ("record = ", "slot = "),
    ("(*slot)", "(*record)"), ("*((f32 *)", "*((s32 *)"), ("load(slot)", "load(record)"), ("0x34", "0x034"), ("0x68", "0102"),
    ("void f(void *base) {", "void f(void *base) {\n    asm(\"nop\");"), ("{\n    f32", "{ f32"), ("ready(record)", "ready(record) && more()"), ("&& ((", "&& (("),
]
ROW_EDITS = [
    lambda r: r[:-1], lambda r: [(k, a, b.replace("0xe", "0xf")) for k, a, b in r], lambda r: [(k, a.replace("0x68", "0x6c"), b) for k, a, b in r],
    lambda r: [r[1], r[0]] + r[2:], lambda r: r + r, lambda r: [(k, a, b.replace("lwc1", "lw")) for k, a, b in r],
    lambda r: [(k, a.replace("0xe", "0o"), b) for k, a, b in r], lambda r: [(k, a.replace("0x68", "0070"), b) for k, a, b in r],
    lambda r: [(k, a.replace("lb", "lbu"), b) for k, a, b in r], lambda r: [("o", "", "lw $v0, 0x68($s7)"), ("o", "", "lwc1 $f0, 0x34($v0)")] + r,
    lambda r: [(k, a, b.replace("0x34", "52")) for k, a, b in r],
]
HEADERS = ["", "", "", "", "#define s8 volatile char", "#define foo 1", "typedef volatile int vi;", "#define f32 float", "#define table 1", "#undef x\n#define M \\\n  1",
           "typedef f32 g32;"]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(r) for r in ROWS]
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        rows = [tuple(r) for r in rng.choice(ROW_EDITS)(rows)]
    return [src, "f" if rng.random() < .97 else "g", [list(r) for r in rows], rng.choice(HEADERS)]


FUNCTIONS = {"guard_load_order.variants": args}
