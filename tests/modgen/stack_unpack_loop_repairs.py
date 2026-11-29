"""Generators for stack_unpack_loop_repairs (tests/module_diff.py): the module's own record-unpacker draft in m2c's
dialects (cast chains, M2C_FIELD, typed cursors, do/while, the printed form with home slots), with mutations that make the
reader decline, and the target assembly with its stack-argument stores."""
import re

from modgen.common import mutate

SOURCE = '''s32 g();

s32 f(s32 arg0, void *arg1, s32 arg2) {
    u8 temp_t4;
    s32 sp28;
    s16 sp30;
    s16 sp38;
    s16 sp48;
    s16 sp4A;
    s32 *var_a;
    s32 *var_b;
    s32 *var_e;
    void *var_src;

    var_src = arg1;
    sp48 = (*(u8 *)((char *)(arg1) + 0)) >> 2;
    sp4A = (*(u8 *)((char *)(arg1) + 1)) & 0x3F;
    var_a = &sp28;
    var_b = &sp30;
    var_e = &sp38;
    loop: {
        var_a += 2;
        temp_t4 = (*(u8 *)((char *)(var_src) + 2));
        var_src += 3;
        *(s16 *)((char *)(var_a) + -2) = (s16) (temp_t4 >> 3);
        *(s16 *)var_b = (s16) ((*(u8 *)((char *)(var_src) + -1)) & 7);
        var_b += 2;
        *(s16 *)((char *)(var_e) + 2) = (s16) ((*(u8 *)((char *)(var_src) + 0)) & 0xF);
        *(s16 *)var_e = (s16) ((*(u8 *)((char *)(var_src) + 0)) >> 4);
        var_e += 4;
    }
    if (var_a != &sp30) goto loop;
    g(arg0, &sp48, &sp28, &sp30);
    return 0;
}
'''
ASM = '''addiu      $sp, $sp, -0x70
sw         $ra, 0x1C($sp)
sw         $a0, 0x70($sp)
sw         $a2, 0x78($sp)
addiu      $t5, $sp, 0x38
sw         $t5, 0x10($sp)
lw         $t8, 0x78($sp)
lw         $a0, 0x70($sp)
addiu      $a1, $sp, 0x48
addiu      $a2, $sp, 0x28
addiu      $a3, $sp, 0x30
jal        g
sw         $t8, 0x14($sp)
'''
EDITS = [("goto loop;", "return 1;"), ("if (var_a != &sp30)", "if (var_a != &sp34)"), ("var_b += 2;", "var_b += 2; g(var_b);"), ("s16 sp48;", "s32 sp48;"),
         ("var_e += 4;", "var_e += 6;"), ("(s16) (temp_t4 >> 3);", "(s16) ((temp_t4 >> 3) | (arg2 & 1));"), ("var_src += 3;", "var_src += 05;"),
         ("sp4A = ", "sp4B = "), ("s16 sp30;", "s16 sp30;\n    s16 sp32;"), ("u8 temp_t4;", "u8 temp_t4;\n    u8 temp_t5;"), ("temp_t4 = (*", "temp_t4 = temp_t4 + (*"),
         ("g(arg0,", "g(arg0, arg2,"), ("var_a != &sp30", "var_a != &sp28"), ("+ -2)", "+ -1)"), ("& 7", "& 07"), ("0x3F", "0x3f"), ("void *arg1", "u8 *arg1"),
         ("    return 0;", "    i = 1;\n    return 0;"), ("s32 sp28;", "s16 sp28;"), ("var_a = &sp28;", "var_a = &sp28; var_a = &sp28;"), ("loop:", "again:"), ("var_src = arg1;", "var_src = arg2;"),
         ("(*(u8 *)((char *)(var_src) + 0)) >> 4", "(*(u16 *)((char *)(var_src) + 0)) >> 4")]
ASM_EDITS = [("0x70", "0x78"), ("sw         $t8, 0x14($sp)", "sw         $t8, 0x18($sp)"), ("jal        g", "jal        h"), ("-0x70", "-070"), ("sw         $t5, 0x10($sp)\n", ""),
             ("0x38", "0x48"), ("lw         $t8, 0x78($sp)\n", ""), ("lw         $t8, 0x78($sp)", "lw         $t8, 0x74($sp)")]


def dialect(rng, src):
    k = rng.random()
    if k < .2:
        src = re.sub(r'\(\*\((\w+) \*\)\(\(char \*\)\((\w+)\) \+ (-?\w+)\)\)', r'M2C_FIELD(\2, \1 *, \3)', src)
        src = src.replace('s32 *var_b;', 's16 *var_b;').replace('*(s16 *)var_b = ', '*var_b = ')
        src = src.replace('    loop: {', '    do {').replace('    }\n    if (var_a != &sp30) goto loop;', '    } while (var_a != &sp30);')
    elif k < .4:
        src = re.sub(r'\(\*\(u8 \*\)\(\(char \*\)\((\w+)\) \+ (-?\w+)\)\)', r'(*((u8 *) (((char *) \1) + \2)))', src)
        src = re.sub(r'\*\(s16 \*\)\(\(char \*\)\((\w+)\) \+ (-?\w+)\)', r'*((s16 *) (((char *) \1) + (\2)))', src)
        src = src.replace('var_b += 2;', 'var_b = var_b + 2;').replace('    loop: {', '    loop:\n    {')
        src = src.replace('    if (var_a != &sp30) goto loop;', '    if (var_a != (&sp30))\n    {\n        goto loop;\n    }')
        if rng.random() < .8:
            src = src.replace('    var_src = arg1;', '    int *__repair_home0 = &arg0;\n    var_src = arg1;').replace('g(arg0, &sp48', 'g(*__repair_home0, &sp48')
    elif k < .5:
        src = src.replace('s32 *var_a;', 'M2C_UNK *var_a;')
    return src


def args(rng):
    src = dialect(rng, SOURCE)
    src = mutate(rng, src, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    asm = mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 0, 0, 1)) if rng.random() < .85 else ""
    return [src, rng.choice(["f"] * 15 + ["h"]), asm]


def n_args(rng):
    return [dialect(rng, SOURCE)]


def call_args(rng):
    params = ["arg0", "arg1", "arg2", "arg3"][:rng.randint(1, 4)]
    return [mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 1, 1, 2)), params]


FUNCTIONS = {"stack_unpack_loop_repairs.variants": args, "stack_unpack_loop_repairs.normalized": n_args,
             "stack_unpack_loop_repairs.without_homes": n_args, "stack_unpack_loop_repairs.call_arguments": call_args}
