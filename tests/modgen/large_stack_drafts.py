"""Generators for large_stack_drafts (tests/module_diff.py): m2c drafts of a 48-byte bulk copy and a 4x4 matrix product, with their assembly."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import mutate

PAIRED = [0, 3, 4, 7, 8, 11, 12, 15]
WORDS = ['0', '4', '8', '0xC']


def fields(types, src="src", dst="dst"):
    out = []
    for offset, kind in types:
        read = f'M2C_FIELD({src}, {kind} *, {offset})'
        value = f'M2C_UNALIGNED32({read})' if kind == 'M2C_UNK' else f'({kind}) {read}'
        out.append(f'M2C_FIELD({dst}, {kind} *, {offset}) = {value};')
    return ' '.join(out)


def transfer(ops, offsets, base):
    regs = (0, 0, 1, 1, 2, 2, 3, 3) if len(ops) == 8 else (0, 0, 1, 1, 2, 3) if len(ops) == 6 else (0, 1, 2, 3)
    return '\n'.join(f'{op} $t{i}, {offset}({base})' for op, offset, i in zip(ops, offsets, regs))


def blob_asm(rng):
    asm = '\n'.join(('addiu $sp, $sp, -48', 'addu $a3, $sp, $zero', 'addiu $a0, $a2, 32', transfer(('lwl', 'lwr') * 4, PAIRED, '$a2'),
                     transfer(('swl', 'swr') * 4, PAIRED, '$a3'), 'addiu $a0, $a2, 32', transfer(('lw',) * 4, WORDS, '$a2'),
                     transfer(('sw',) * 4, WORDS, '$a3'), transfer(('lwl', 'lwr', 'lwl', 'lwr', 'lb', 'lb'), [0, 3, 4, 7, 8, 9], '$a2'),
                     transfer(('swl', 'swr', 'swl', 'swr', 'sb', 'sb'), [0, 3, 4, 7, 8, 9], '$a3'), 'lbu $v0, -46($v0)', 'addiu $sp, $sp, 48'))
    return mutate(rng, asm, [('sb $t3, 9($a3)', 'sb $t3, 10($a3)'), ('addu $a3, $sp, $zero', 'or $a3, $sp, $zero'), ('-46($v0)', '-0x2E($v0)'),
                             ('-46($v0)', '-45($v0)'), ('-48', '-0x30'), ('-48', '-64'), ('addiu $sp, $sp, 48', 'addiu $sp, $sp, 40'), ('$a2', '$a3'),
                             ('lwr $t0', 'lwr $t1'), ('lw $t0, 0($a2)', 'lw $t0, 0($a0)'), ('addiu $a0, $a2, 32', 'addiu $a0, $a2, 0x20'),
                             ('addiu $a0, $a2, 32', 'addiu $a0, $a2, 16'), ('lb $t3', 'lbu $t3'), ('$a3', '$t0'), ('swl $t0, 0($a3)', 'swl $t0, 00($a3)'),
                             ('lwl $t1, 4($a2)', 'lwl $t1, 010($a2)'), ('$sp, $zero', '$sp, $a1'), ('# x', '')], rounds=(0, 0, 0, 0, 1, 1, 2))


def blob_source(rng):
    base = rng.choice(["backing", "backing", "blob", "D_80001000"])
    flag = rng.choice(["mode", "mode", "flag"])
    index = rng.choice(["index", "index", "i"])
    src, dst = rng.choice([("src", "dst")] * 6 + [("src", "src"), ("a", "b")])
    types = ("M2C_UNK *", "void *")
    draft = f'''
extern M2C_UNK {base};
extern u8 *{flag};
u8 f(s8 {index}) {{
    M2C_UNK *{src};
    void *{dst};
    {src} = &{base};
    {dst} = sp;
    if (((s32) sp | (s32) &{base}) & 3) {{
        do {{
            {fields(zip(WORDS, ('M2C_UNK',) * 4), src, dst)}
            {src} += 0x10;
            {dst} += 0x10;
        }} while ({src} != (&{base} + 0x20));
    }} else {{
        do {{
            {fields(zip(WORDS, ('s32',) * 4), src, dst)}
            {src} += 0x10;
            {dst} += 0x10;
        }} while ({src} != (&{base} + 0x20));
    }}
    {fields(zip((0, 4, 8, 9), ('M2C_UNK', 'M2C_UNK', 's8', 's8')), src, dst)}
    if (*{flag} != 3) {{
        return M2C_FIELD((sp + {index}), u8 *, -0x2E);
    }}
    return *(sp + {index});
}}
'''
    return mutate(rng, draft, [('dst += 0x10;', 'dst += 0x20;'), ('0x20));', '0x30));'), ('u8 f(s8', 'u8 f(s16'), ('extern u8 *mode', 'extern s8 *mode'), (' = sp;', ' = sp + 4;'),
                               ('M2C_UNK *src;', 'M2C_UNK *src;\n    s32 other;'), ('& 3', '& 7'), ('!= 3', '!= 4'), ('-0x2E', '-0x2F'), ('} else {', '} else if (x) {'),
                               ('s8 index', 's8 idx'), ('extern M2C_UNK backing;', 'extern M2C_UNK backing;\nextern M2C_UNK backing2;'), ('void *dst;', 'u8 *dst;'),
                               ('(s32) sp', '(s32) sp2'), ('#', '')], rounds=(0, 0, 0, 0, 1, 1, 2))


def matrix_source(rng):
    floats = ('leftrow', 'outrow', 'localrow', 'cell', 'leftcell', 'copybase', 'write', 'read')
    counters = ('row', 'column', 'columnbytes', 'inner', 'rightrow', 'copyrow', 'copycol')
    decl = ' '.join(f'f32 *{n};' for n in floats) + ' f32 product; f32 value; ' + ' '.join(f's32 {n};' for n in counters)
    src = '''
void f(f32 *a, s32 b, f32 *dst) {
    DECLARATIONS
    leftrow = a;
    outrow = dst;
    row = 0;
    localrow = sp;
    do {
        column = 0;
        cell = localrow;
        columnbytes = 0;
    columns:
        *cell = 0.0f;
        inner = 0;
        leftcell = leftrow;
        rightrow = b;
    multiply:
        product = *leftcell * *(columnbytes + rightrow);
        leftcell += 4;
        rightrow += 0x10;
        inner += 1;
        *cell += product;
        if (inner < 4) { goto multiply; }
        cell += 4;
        column += 1;
        columnbytes += 4;
        if (column < 4) { goto columns; }
        leftrow += 0x10;
        row += 1;
        localrow += 0x10;
    } while (row < 4);
    copyrow = 0;
    copybase = sp;
    do {
        copycol = 0;
        write = outrow;
        read = copybase;
    copycolumns:
        value = *read;
        read += 4;
        copycol += 1;
        *write = value;
        write += 4;
        if (copycol < 4) { goto copycolumns; }
        copybase += 0x10;
        copyrow += 1;
        outrow += 0x10;
    } while (copyrow < 4);
}
'''.replace('DECLARATIONS', decl)
    return mutate(rng, src, [('*write = value;', '*write = product;'), ('f32 *a, s32 b', 'f32 *a, s32 c'), ('rightrow = b;', 'rightrow = a;'), ('inner < 4', 'inner < 5'),
                             ('f32 product;', 's32 product;'), ('f32 value;', ''), ('s32 row;', 's32 row; s32 row;'), ('row += 1;', 'row += 2;'), ('multiply', 'columns'),
                             ('leftrow = a;', 'leftrow = b;'), ('void f(', 'int f('), ('localrow = sp;', 'localrow = sp + 4;'), ('} while (copyrow < 4);', '} while (copyrow < 5);'),
                             ('f32 *cell;', 'f32 *cell; f32 *a;')], rounds=(0, 0, 0, 1, 1, 2))


def matrix_asm(rng):
    asm = ('addiu $sp, $sp, -64\naddu $t0, $sp, $zero\naddu $t1, $sp, $zero\nmul.s $f0, $f0, $f2\nadd.s $f0, $f0, $f2\n' + ('lwc1 $f0, 0($a0)\n' * 4) + ('swc1 $f0, 0($a1)\n' * 2)
           + ('slti $v0, $a0, 4\n' * 5) + 'addiu $sp, $sp, 64\n')
    return mutate(rng, asm, [('mul.s', 'div.s'), ('-64', '-0x40'), ('-64', '-60'), ('addu $t1', 'addiu $t1'), ('add.s', 'sub.s'), ('slti $v0, $a0, 4\n', 'slti $v0, $a0, 0x4\n'),
                             ('swc1 $f0, 0($a1)\n', ''), ('lwc1 $f0, 0($a0)\n', ''), ('addiu $sp, $sp, 64', 'addiu $sp, $sp, 070'), ('or', 'or')], rounds=(0, 0, 0, 1, 1))


def rewrite_args(rng):
    k = rng.random()
    if k < .5:
        src, asm = blob_source(rng), blob_asm(rng) if rng.random() < .8 else matrix_asm(rng)
    else:
        src, asm = matrix_source(rng), matrix_asm(rng) if rng.random() < .8 else blob_asm(rng)
    if rng.random() < .03:
        src = src.replace(" = sp;", " = 0;")
    context = rng.choice([""] * 9 + ["extern u8 backing[42];", "#define bytes 1", "extern s32 mode;"])
    return [src, "f" if rng.random() < .95 else "g", asm, context]


def applies_args(rng):
    return [rng.choice([blob_asm, matrix_asm])(rng) if rng.random() < .9 else "lwr swr\nmul.s swc1\n"]


FUNCTIONS = {"large_stack_drafts.rewrite": rewrite_args, "large_stack_drafts.applies": applies_args}
