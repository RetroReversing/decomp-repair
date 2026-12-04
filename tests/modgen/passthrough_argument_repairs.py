"""Generators for passthrough_argument_repairs: `variants` (plain and with the target's entry evidence, `resolve` and
`indirect` as tables), `entry_wrapper_applies` and `missing_entry_argument`, on the module's own shapes, mutated.
`shifted_call_variants` and its row helpers are not ported (no dispatch arm)."""
from decomprepair import passthrough_argument_repairs as module

from . import common

SOURCE = '''s32 g();
s32 h(s32, s32);

s32 f(s32 arg0, void *arg1, s32 arg2) {
    if (D != NULL) {
        g(arg0, D, M2C_FIELD(arg1, s32 *, 0xC), M2C_FIELD(arg1, s32 *, 0x24));
        return 1;
    }
    h(arg0, arg2);
    return 0;
}
'''
SOURCES = [SOURCE, SOURCE.replace('s32 g();', 's32 g(s32, void *, s32, s32);'),
           'f32 g(u16 *);\nvoid f(s32 arg0) {\n    u16 sp10;\n\n    h(g(&sp10), arg0);\n}\n',
           's32 func_8007A974();\ns32 func_8007AA40(void *arg0, s32 arg1, s32 *arg2) {\n    func_8007A974();\n    return *arg2;\n}\n',
           'extern s32 g();\nvoid f(s32 arg0, s32 arg1) {\n    g(arg1);\n}\n',
           'void g();\nvoid f(u8 a, s16 b, void *c, f32 d) {\n    g();\n}\n']
EDITS = [("s32 g();", "s32 g(s32, void *, s32, s32);"), ("s32 g();", "extern s32 g();"), ("arg0, D", "arg1, D"), ("h(arg0, arg2)", "h(arg0)"),
         ("f(s32 arg0", "f(void"), ("s32 arg2)", "s32)"), ("void *arg1", "f32 arg1"), ("h(s32, s32);", "h(s32, s32, ...);"), ("g(arg0", "g(arg2"),
         ("s32 f(", "static s32 f("), ("u16 sp10", "u16 sp10;\n    g(&sp10)"), ("g(&sp10)", "g(&sp10, 1)"), ("g();", "g(1, 2, 3, 4, 5, 6, 7, 8);"),
         ("func_8007A974();", "func_8007A974(arg0);"), ("u8 a", "a"), ("f32 d", "f64 d"), ("s32 g();", "s32 g(void);"), ("g(arg0, D", "h(arg0, D"),
         ("s32 *arg2", "s32 arg2")]
ASM = '''addiu $sp, $sp, -24
sw $ra, 16($sp)
jal g
nop
jal h
nop
lw $ra, 16($sp)
jr $ra
addiu $sp, $sp, 24
'''
ASM_EDITS = [("jal g", "jal func_80001000"), ("jal g\nnop", "jal g\naddiu $a0, $zero, 1"), ("jal h", "jal g"), ("sw $ra, 16($sp)", "move $a0, $a1\nsw $ra, 16($sp)"),
             ("nop\njal h", "beqz $a1, .L1\nnop\njal h"), ("jal g\nnop", "jal g\nmove $a1, $a0"), ("sw $ra", "xxx $ra"), ("addiu $sp, $sp, -24", "move $a2, $a0"),
             ("jal g", "move $a0, $zero\njal g"), ("jal h\nnop", "jal h\nmove $a2, $v0"), ("jal g", "jal g\n.L1:"), ("nop\njal h", "nop\n/* 00 80001000 00000000 */ nop\njal h")]
HEADERS = ["", "", "", "s32 g(s32, void *, s32, s32);", "void g(void);", "s32 g(s32, ...);", "u8 g(s32);", "#define arg0 1", "s32 h(s32);"]
RESOLVE = [None, None, [["g", 0x80001000]], [["h", 0x80001004], ["g", 0x80001000]]]


def variants_args(rng):
    source = common.mutate(rng, rng.choice(SOURCES), EDITS, (0, 0, 0, 1, 1, 2))
    name = rng.choice(["f"] * 8 + ["func_8007AA40", "missing"])
    header = rng.choice(HEADERS)
    callees = rng.choice(["", "", "", "s32 g(s32 a, s32 b, s32 c, s32 d) {}", "void g(void) {}"])
    if rng.random() < .5:
        return [source, name, None, None, header, callees, 0, None, 0, None, None]
    asm = common.mutate(rng, ASM, ASM_EDITS, (0, 0, 0, 1, 1, 2))
    selected = rng.choice([None, None, "g", "h", "func_8007A974", "gg"])
    return [source, name, asm if rng.random() > .05 else None, rng.choice(["mips", "mips", "mips", "arm"]), header, callees, 1, selected,
            rng.choice([0, 0, 1, 2, 3]), rng.choice(RESOLVE), rng.choice([None, None, [[2, [5, 6]]]])]


def _variants_py(source, name, asm, arch, header, callees, require, selected, slot, resolve, indirect):
    return module.variants(source, name, asm=asm, arch=arch, header=header, callees=callees, require_evidence=bool(require),
                           selected_call=selected, selected_slot=slot, resolve=None if resolve is None else dict(map(tuple, resolve)).get,
                           indirect=None if indirect is None else {k: list(v) for k, v in indirect})


WRAP_SOURCES = ['M2C_UNK g(M2C_UNK); /* extern */\nvoid f(void) {\n    g(2);\n}\n',
                'M2C_UNK load(M2C_UNK *); /* extern */\nextern M2C_UNK table;\nvoid f(void) {\n    load(&table);\n    finish();\n}\n',
                'M2C_UNK read(s32); /* extern */\nextern void *state;\nvoid f(void) {\n    read(M2C_FIELD(state, s32 *, 12));\n}\n',
                'M2C_UNK memset(s32, s32); /* extern */\nvoid f(void) {\n    memset(0, 64);\n}\n',
                'M2C_UNK g(s32); /* extern */\nextern s32 gv;\nvoid f(void) {\n    g(gv);\n}\n']
WRAP_ASMS = ['''addiu $sp, $sp, -0x18
sw $ra, 0x10($sp)
jal g
addiu $a1, $zero, 0x2
lw $ra, 0x10($sp)
jr $ra
addiu $sp, $sp, 0x18
''', '''addiu $sp, $sp, -24
sw $ra, 16($sp)
lui $a1, %hi(table)
jal load
addiu $a1, $a1, %lo(table)
jal finish
nop
lw $ra, 16($sp)
jr $ra
addiu $sp, $sp, 24
''', '''lui $v0, %hi(state)
lw $v0, %lo(state)($v0)
addiu $sp, $sp, -24
sw $ra, 16($sp)
jal read
lw $a1, 0xC($v0)
lw $ra, 16($sp)
jr $ra
addiu $sp, $sp, 24
''', '''addiu $sp, $sp, -24
sw $ra, 16($sp)
move $a1, $zero
jal memset
addiu $a2, $zero, 0x40
lw $ra, 16($sp)
jr $ra
addiu $sp, $sp, 24
''', '''lui $a1, %hi(gv)
lw $a1, %lo(gv)($a1)
addiu $sp, $sp, -24
sw $ra, 16($sp)
jal g
nop
lw $ra, 16($sp)
jr $ra
addiu $sp, $sp, 24
''']
WRAP_EDITS = [("0x2\n", "3\n"), ("$a1", "$a0"), ("jal finish", "jal cleanup"), ("0x2\n", "-0x1\n"), ("addiu $a1, $zero, 0x2", "addu $a1, $zero, $zero"),
              ("0xC", "0x10"), ("0xC($v0)", "($v0)"), ("0xC($v0)", "0($v0)"), ("0x40", "64"), ("16($sp)", "20($sp)"), ("-24", "-0x18"), ("nop\nlw", "lw"),
              ("move $a1, $zero", "addu $a1, $zero, $zero"), ("g(2)", "g(0)"), ("g(2)", "g(-1)"), ("void f(void)", "void f(int a)"), ("memset(0, 64)", "memset(0, 32)"),
              ("M2C_UNK g(", "M2C_UNK h("), ("M2C_FIELD(state, s32 *, 12)", "*state"), ("/* extern */", ""), ("f(void)", "f(void)")]


def wrapper_pair(rng):
    k = rng.randrange(len(WRAP_SOURCES))
    return (common.mutate(rng, WRAP_SOURCES[k], WRAP_EDITS, (0, 0, 0, 1, 1)),
            common.mutate(rng, WRAP_ASMS[k] if rng.random() < .9 else rng.choice(WRAP_ASMS), WRAP_EDITS, (0, 0, 0, 1, 1, 2)))


def entry_args(rng):
    source, asm = wrapper_pair(rng)
    return [source, rng.choice(["f"] * 10 + ["g"]), asm, rng.choice(["", "", "", "void g(s32);", "void load(void *);", "#define arg0 1", "int memset(void);"])]


def applies_args(rng):
    return [wrapper_pair(rng)[1]]


FUNCTIONS = {"passthrough_argument_repairs.variants": variants_args, "passthrough_argument_repairs.missing_entry_argument": entry_args,
             "passthrough_argument_repairs.entry_wrapper_applies": applies_args}
WRAPPERS = {"passthrough_argument_repairs.variants": _variants_py}
