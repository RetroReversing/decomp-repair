"""Generators for measured_varbyte_lookup (tests/module_diff.py): the source and rows of tests/test_measured_varbyte_lookup.py with random names
and mutations on each guard; the assembly feeds the real passthrough_argument_repairs, so the forwarded family appears when the entry a0 reaches the call."""
from .common import mutate

SOURCE = '''
{define}
{decl} /* extern */
void *{fn}(void *{dst}, void *{src}) {{
    u8 {index};
    void *{cursor};
    {cursor} = (void *)({src}); {cursor} = (void *)((char *){cursor} + (s32)(1));
    {index} = M2C_FIELD({src}, u8 *, 0);
    if ({index} & 0x80) {{
        {index} = (({index} & 0x7F) << 8) | M2C_FIELD({src}, u8 *, 1);
        {cursor} += 1;
    }}
    {call}(M2C_FIELD(M2C_FIELD({dst}, void **, 0x70), s32 *, 0x10) + ({index} * 7));
    return {cursor};
}}
'''
DEFINE = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))"
ASMS = ["""glabel f
addiu $sp, $sp, -24
sw $ra, 16($sp)
lw $v0, 112($a0)
lw $v0, 16($v0)
jal {call}
addu $a0, $v0, $v1
lw $ra, 16($sp)
jr $ra
addiu $sp, $sp, 24
endlabel f""", """glabel f
addiu $sp, $sp, -24
sw $ra, 16($sp)
lbu $v0, 0($a1)
jal {call}
nop
move $v0, $a1
lw $ra, 16($sp)
jr $ra
addiu $sp, $sp, 24
endlabel f""", """glabel f
move $a0, $a1
jal {call}
nop
jr $ra
nop
endlabel f"""]


def args(rng):
    call = rng.choice(["apply", "apply", "run"])
    index, cursor, src, dst = rng.choice([("index", "cursor", "src", "dst"), ("i", "c", "s", "d"), ("index", "cursor", "src", "index")])
    source = SOURCE.format(define=DEFINE, decl=f"M2C_UNK {call}(s32);", fn="f", index=index, cursor=cursor, src=src, dst=dst, call=call)
    source = mutate(rng, source, [
        (f"u8 {index};", f"volatile u8 {index};"), (f"{cursor} += 1;", f"{cursor} += 2;"), (f"return {cursor};", f"use({index}); return {cursor};"),
        ("(*(type_ptr)", "(effect(), *(type_ptr)"), ("0x80", "0x40"), ("* 7", "* 0x7"), ("0x7F", "0x7E"), ("void *f(", "void *g("),
        ("/* extern */", "/* extern */ #"), (f"void *{dst}, void *{src}", f"void *{src}, void *{dst}"), ("M2C_FIELD(", "M2C_FIELD ("),
        (DEFINE, ""), (DEFINE, DEFINE + "\n#undef M2C_FIELD"), ("u8 *, 1", "u8 *, 2"), (f"void *{cursor};", f"void *{cursor}; asm(1);"),
    ])
    rows = [('r', 'lbu $v1, ($s0)', 'lbu $v1, ($a1)'), ('<', 'andi $v1, $v1, 0x7f', ''), ('i', 'lbu $v0, ($s0)', 'lbu $v1, 1($a1)'),
            ('<', 'sll $v1, $v1, 8', ''), ('<', 'or $v1, $v1, $v0', ''), (' ', f'jal {call}', f'jal {call}')]
    k = rng.random()
    if k < .08:
        rows.pop(rng.randrange(len(rows)))
    elif k < .14:
        rows[1], rows[2] = rows[2], rows[1]
    elif k < .18:
        rows[0] = ('r', 'lbu $v1, ($s0)', 'lbu $v1, ($a0)')
    elif k < .2:
        rows = []
    header = rng.choice([""] * 8 + [f"#define {index} other()", "typedef volatile int u32;", "#undef M2C_FIELD"])
    asm = rng.choice(ASMS).format(call=call)
    return [source, "f" if rng.random() < .97 else "g", header, rows, asm]


FUNCTIONS = {"measured_varbyte_lookup.variants": args}
