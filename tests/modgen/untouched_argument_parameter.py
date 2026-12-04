"""Generators for untouched_argument_parameter (tests/module_diff.py): the source, assembly and callee definition of
tests/test_untouched_argument_parameter.py with mutations (prototypes, varargs, extra arguments, written/branching asm, headers, callees)."""
from .common import mutate, test_constants

_C = test_constants("untouched_argument_parameter")
SOURCE, ASM, CALLEE = _C["SOURCE"], _C["ASM"], _C["CALLEE"]

SRC_EDITS = [
    ("s32 load(s32, s32);", "s32 load();"), ("s32 load(s32, s32);", "s32 load(s32, ...);"), ("void f(s32 arg0)", "void f(s32 arg0, s32 arg1)"), ("void f(s32 arg0)", "void f(s32 arg0, ...)"),
    ("load(M2C_FIELD(temp_v0, s32 *, 0), ", "load(M2C_FIELD(temp_v0, s32 *, 0), 0, "), ("s32 load(s32, s32);", "s32 load(s32, s32, s32);"), ("void f(s32 arg0)", "void f(s32 a)"),
    ("void f(s32 arg0)", "void f(void)"), ("load(M2C_FIELD", "other(load(M2C_FIELD"), ("    load(", "    if (arg0) { load(1, 2); }\n    load("), ("void f", "void g(void);\nvoid f"),
    ("s32 load(s32, s32);", "s32 load(s32 a, s32 b);"), ("temp_v0, s32 *, 8)", "temp_v0, s32 *, 8), 5"), ("load(", "load ("),
]
ASM_EDITS = [
    ("/* 1C 8000101C AFBF0010 */", "/* 1A 8000101A 00002821 */  addu       $a1, $zero, $zero\n/* 1C 8000101C AFBF0010 */"),
    ("/* 1C 8000101C AFBF0010 */", "/* 1A 8000101A 10800002 */  beqz       $a0, .L1\n/* 1C 8000101C AFBF0010 */"),
    ("lw         $a2, 0x8($v0)", "lw         $a3, 0x8($v0)"), ("lw         $a0, 0x0($v0)", "lw         $a1, 0x0($v0)"), ("jal        load", "jal        other"),
    ("/* 2C 8000102C 00000000 */  nop", "/* 2C 8000102C 00000000 */  addiu      $a3, $zero, 4"), ("sll        $v0, $a0, 1", "sll        $v0, $a1, 1"),
    ("lw         $a2, 0x8($v0)", "mtc1       $v0, $f12"), ("addiu      $sp, $sp, -0x18", "move       $a1, $a0\n/* 0 0 0 */  addiu      $sp, $sp, -0x18"),
    ("jal        load", "jal        f"),
]
HEADER_EDITS = [("", "void f(s32);"), ("", "void f(s32, s32);"), ("", "s32 load(s32, s32, s32, s32);"), ("", "s32 load(s32, s32, s32);"), ("", "void f(void);"),
                ("", "s32 load(s32, ...);"), ("", "void f();")]
CALLEE_EDITS = [("void load(s32 arg0, void *arg1, s32 arg2)", "void load(s32 arg0, s32 arg1)"), ("void load(s32 arg0, void *arg1, s32 arg2)", "void load(s32 arg0, void (*cb)(s32), s32 arg2)"),
                ("void load(s32 arg0, void *arg1, s32 arg2) {\n}\n", "void load(s32 arg0, void *arg1, s32 arg2) {\n}\nvoid load(s32 a, s32 b, s32 c) {\n}\n"),
                ("{\n}", "{\n}"), ("s32 arg0, ", "")]


def args(rng):
    src = mutate(rng, SOURCE, SRC_EDITS, rounds=(0,) * 4 + (1, 1, 2))
    asm = mutate(rng, ASM, ASM_EDITS, rounds=(0,) * 5 + (1, 2))
    header = rng.choice([""] * 4 + [mutate(rng, "", HEADER_EDITS, rounds=(1,))[:0] + rng.choice(HEADER_EDITS)[1]])
    callees = rng.choice([""] * 2 + [mutate(rng, CALLEE, CALLEE_EDITS, rounds=(0, 0, 1, 2))] * 3)
    if rng.random() < .03:
        asm = ""
    return [src, "f" if rng.random() < .97 else "nope", asm, header, callees]


FUNCTIONS = {"untouched_argument_parameter.variants": args}
