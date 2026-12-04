"""Generators for measured_forward_entry_pointer (tests/module_diff.py): the source and assembly of tests/test_measured_forward_entry_pointer.py,
spelled with random names and mutated so each guard (entry path, argument writes, macros, prototypes, call count) is reached both ways."""
from .common import mutate

SOURCE = '''{decl}
{ret} emit(void *{arg}, s32 word{extra}) {{
    void *out;
    out = M2C_FIELD({arg}, void **, 20);
    M2C_FIELD({arg}, void **, 20) = (void *)(out + 8);
    M2C_FIELD(out, s32 *, 0) = 0x12340007;
    M2C_FIELD(out, s32 *, 4) = word;
    {callee}({lit});
}}'''
ASM = '''glabel emit
addiu $sp, $sp, -24
sw $ra, 16($sp)
lw $v1, 20($a0)
lui $a2, 0x1234
ori $a2, $a2, 7
addiu $v0, $v1, 8
sw $v0, 20($a0)
sw $a2, 0($v1)
jal {callee}
sw $a1, 4($v1)
lw $ra, 16($sp)
jr $ra
addiu $sp, $sp, 24
endlabel emit'''


def args(rng):
    callee = rng.choice(["follow", "follow", "next_step"])
    arg = rng.choice(["ctx", "ctx", "p"])
    decl = rng.choice([f"M2C_UNK {callee}(M2C_UNK);", f"void {callee}(s32);", f"extern u32 {callee}(u32);", f"M2C_UNK {callee}(s32);", f"void {callee}(u32);"] * 3 + [f"s32 {callee}(void *);", ""])
    source = SOURCE.format(decl=decl, ret=rng.choice(["void", "void", "s32", "u32", "int"]), arg=arg, extra=rng.choice(["", "", ", s32 y"]),
                           callee=callee, lit=rng.choice(["0x12340007", "5", "0", "x"]))
    source = mutate(rng, source, rounds=(0,) * 6 + (1, 2), edits=[
        (f"{callee}(", f"{callee} ("), (f"    {callee}(", f"    {callee}(1); {callee}("), (f"void *out;", f"void *out; {arg} = out;"),
        ("word;", f"word; {arg}++;"), ("emit(", "emit2("), ("void *out;", f"void *out; s32 {arg}x;"), ("{", "{ /* x */"),
        (f"{callee}(", f"{callee}(1) + {callee}("), ("void *ctx", "s32 ctx"), (f"void *{arg}", f"void *{arg}, s32 *z"), (arg, f"&{arg}"),
    ])
    asm = ASM.format(callee=callee)
    asm = mutate(rng, asm, rounds=(0,) * 6 + (1, 2), edits=[
        (f"jal {callee}", f"move $a0, $zero\njal {callee}"), ("sw $a1, 4($v1)", "move $a0, $zero"), (f"jal {callee}", f"beqz $v0, 4\nnop\njal {callee}"),
        (f"jal {callee}", f"jal {callee}\nnop\njal other"), ("lw $v1, 20($a0)", "lw $a0, 20($a0)"), ("endlabel emit", f"j {callee}"),
    ])
    rows = [(" ", f"jal {callee}", f"jal {callee}")]
    if rng.random() < .3:
        rows.append(("r", "lui $a2, 0x1234", "lui $a2, 0x4"))
    if rng.random() < .1:
        rows = [(" ", "jal other", "jal other")]
    if rng.random() < .05:
        rows = rows + [(" ", "jal two", "jal two")]
    header = rng.choice([""] * 8 + [f"void {callee}(int);", f"#define {arg} other", f"#define {callee} g", "#define emit h"])
    return [source, "emit" if rng.random() < .97 else "nope", header, rows, asm]


FUNCTIONS = {"measured_forward_entry_pointer.variants": args}
