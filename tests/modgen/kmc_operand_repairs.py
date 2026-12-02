"""Generators for kmc_operand_repairs (tests/module_diff.py): assembly rows shaped as the module's own tests (reversed addu,
swapped FP loads before a compare, a mask register `and` in either order) with C sources for each rewrite (typed index and pointer
sums, float comparisons, `&=` masks, expression masks, a mask kept in a local, m2c field reads), and spoilers."""
from . import common

ADDRESS = [('r', 'addu $a0, $v0, $v1', 'addu $a0, $v1, $v0')]
ADDRESS_SAME = [(' ', 'addu $a0, $v0, $v1', 'addu $a0, $v0, $v1')]
FLOAT = [('r', 'lwc1 $f2, 0($a0)', 'lwc1 $f4, 4($a0)'), ('r', 'lwc1 $f4, 4($a0)', 'lwc1 $f2, 0($a0)'), (' ', 'c.lt.s $f2, $f4', 'c.lt.s $f2, $f4')]
FLOAT_BAD = [('r', 'lwc1 $f2, 0($a0)', 'lwc1 $f2, 4($a0)'), ('r', 'ldc1 $f4, 4($a0)', 'ldc1 $f2, 0($a0)'), (' ', 'c.le.d $f2, $f4', 'c.le.d $f2, $f4')]
SWAPPED = [(' ', 'lw $v1, 0x58($s0)', 'lw $v1, 0x58($s0)'), (' ', 'addiu $v0, $zero, -0x1c1', 'addiu $v0, $zero, -0x1c1'),
           ('r', 'and $v0, $v0, $v1', 'and $v0, $v1, $v0')]
SAME = [(' ', 'and $v0, $v1, $v0', 'and $v0, $v1, $v0')]
TARGET_FIRST = [(' ', 'lw $v1, 0x58($s0)', 'lw $v0, 0x58($s0)'), ('r', 'addiu $v0, $zero, -0x1c1', 'addiu $v1, $zero, -0x1c1'),
                (' ', 'and $v0, $v0, $v1', 'and $v0, $v0, $v1')]
TARGET_SECOND = [(' ', 'addiu $v1, $zero, -0x1c1', 'addiu $v1, $zero, -0x1c1'), (' ', 'and $v0, $v0, $v1', 'and $v0, $v0, $v1')]
EMPTY = []
ROWSETS = [ADDRESS, ADDRESS_SAME, FLOAT, FLOAT_BAD, SWAPPED, SAME, TARGET_FIRST, TARGET_SECOND, EMPTY, ADDRESS + FLOAT, ADDRESS + SWAPPED,
           FLOAT + SWAPPED, ADDRESS + FLOAT + SWAPPED]

SOURCES = [
    "short *f(short *base, unsigned int i) { return &base[i]; }",
    "short *f(short *base, unsigned int i) { return base + i; }",
    "int *f(int *base, int n) { int *p; p = base + n; return p; }",
    "short *f(short *base) { short *r; r = &base[3]; return r; }",
    "void *f(void *base, int i) { return base + i; }",
    "int f(float a, float b) { if (a <= b) return 1; return 0; }",
    "int f(float a, double b) { while (a < b) { a = a + 1; } return 0; }",
    "int f(f32 a, f32 b, int c) { if (a >= b) return 1; if (b > a) return 2; return c; }",
    "void *f(void *arg0) {\n    u32 *flags = (u32 *)((u8 *)arg0 + 0x58);\n    u32 old = *flags;\n    u32 updated = ~0x1c0U;\n    updated &= old;\n    *flags = updated;\n    return arg0;\n}",
    "void f(unsigned *p) { unsigned v = *p; v &= ~0x1c0; *p = v; }",
    "unsigned f(unsigned v) { return v & 0xFFFFFE3F; }",
    "unsigned f(unsigned v) { return -449 & v; }",
    "unsigned f(unsigned v) { return v & 0xFF; }",
    "unsigned f(unsigned v) { return v & 0xFFFF0; }",
    "unsigned f(unsigned *p) { return p[next()] & ~0x1c0; }",
    "unsigned f(volatile unsigned v) { return v & ~0x1c0; }",
    "unsigned f(unsigned v) { unsigned t = ~0x1c0; unsigned w = v; t &= w; return t; }",
    "unsigned f(unsigned a, unsigned b) { unsigned t = 0x12345678; a = v; t = b & t; return t; }",
    "unsigned f(unsigned a, unsigned b) { unsigned t; a = 1; t = ~ 0x10000; t = t & a; return t & ~0x7FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF; }",
    "unsigned f(unsigned v) { return v & 010000; }",
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\nvoid f(void *arg0) {\n    M2C_FIELD(arg0, s32 *, 0x58) = (s32) (-0x1C1 & M2C_FIELD(arg0, s32 *, 0x58));\n}",
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((char *)(expr) + (offset)))\nvoid f(void *arg0) {\n    M2C_FIELD(arg0, s32 *, 0x58) = (s32) (-0x1C1 & M2C_FIELD(arg0, s32 *, 0x58));\n}",
    "void f(void *arg0) {\n    M2C_FIELD(arg0, s32 *, 0x58) &= ~0x1c0;\n}",
    "int f(float a, float a2) { if (a < a) return 1; if (a2 > a) return 2; return 0; }",
    "short *f(short *base, unsigned int i, int j) { short *p; p = &base[i]; p = base + j; return &base[2]; }",
    "unsigned f(unsigned x, unsigned y) { y = ~0x1c0; return x & y; }",
]
EDITS = [("short *base", "short base"), ("unsigned int i", "int i"), ("unsigned int i", "float i"), ("float b", "int b"), ("a <= b", "a++ <= b"),
         ("return", "volatile int q; return"), ("0x1c0", "0x1C0UL"), ("~0x1c0", "-0x1c0"), (" & ", "&"), ("f(", "f (")]


def row(rng):
    return [rng.choice(["r", " ", " ", "|"]),
            rng.choice(["lwc1 $f2, 0($a0)", "ldc1 $f4, 4($a0)", "and $v0, $v1, $v0", "and $v0, $v0, $v1", "addu $a0, $v1, $v0", "c.lt.s $f2, $f4",
                        "addiu $v0, $zero, -0x1c1", "sw $v0, 0($a0)", "lw $v1, 0($a0)", "addu $a0, $v0, $v1", " c.le.d $f4, $f2 ", "b 0x10", "nop"]),
            rng.choice(["lwc1 $f4, 4($a0)", "and $v0, $v1, $v0", "and $v0, $v0, $v1", "addu $a0, $v0, $v1", "c.lt.s $f2, $f4", "lwc1 $f2, 0($a0)", "nop"])]


def rows(rng):
    r = rng.random()
    if r < .85:
        return [list(x) for x in rng.choice(ROWSETS)]
    return [row(rng) for _ in range(rng.randint(0, 8))]


def variants(rng):
    src = rng.choice(SOURCES) if rng.random() < .97 else common.c_text(rng, 10)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 0, 1))
    header = rng.choice(["", "", "", "#define v read()", "#define i next()", "#define NULL 0", "#define a b"])
    return [src, "f" if rng.random() < .98 else "g", header, rows(rng)]


def evidence(rng):
    return [rows(rng)]


FUNCTIONS = {"kmc_operand_repairs.variants": variants, "kmc_operand_repairs.evidence": evidence,
             "kmc_operand_repairs.mask_evidence": evidence}
