"""Generators for ido_strided_cursor: the three IDO loop shapes (unrolled halfword/word clears, strided float copy) as target assembly with
labels and m2c-shaped C built from the module's own templates, mutated."""
from decomprepair import ido_strided_cursor as module

from . import common

IDS = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "x", "y", "z"]

ASM_EDITS = [("$zero", "$0"), ("sh $zero, 2", "sh $zero, 0x2"), ("addiu $v1, $v1, 8", "addiu $v1, $v1, 0x8"), ("sb $t6, 153", "sb $t6, 0x99"), ("$v0", "$v1"), ("nop", "nop\nnop"),
             ("jr $ra", "jr $31"), ("$f4", "$f6"), ("-4($a0)", "-0x4($a0)"), ("bne", "beq"), ("move $v1, $a0", "or $v1, $a0, $zero"), ("move $v0, $zero", "addu $v0, $zero, $zero"),
             ("sw", "sh"), ("14", "0xE"), ("addiu $a3, $a3, 16", "addiu $a3, $a3, 0x10")]


def asm_for(rng):
    key, (shape, family) = rng.choice(list(module._SHAPES.items()))
    lines = key.split("\n")
    out = []
    labels = {}
    for line in lines:
        if "@" in line:
            head, _, n = line.rpartition("@")
            labels.setdefault(int(n), f".L{rng.randint(0x8000, 0x8fff):X}")
            line = head + labels[int(n)]
        out.append(line)
    text = []
    for i, line in enumerate(out):
        if i in labels:
            text.append(labels[i] + ":")
        text.append(line)
    asm = "\n".join(text) + "\n"
    if rng.random() < .3:
        asm = "glabel f\n" + asm
    return key, shape, family, common.mutate(rng, asm, ASM_EDITS, (0, 0, 0, 1, 1, 2))


SRC_EDITS = [("M2C_FIELD", "FIELD"), ("do {", "do {  "), (" = 0;", " = 1;"), ("} while", "} while  "), ("void ", "int ")]


def args(rng):
    import re
    key, shape, family, asm = asm_for(rng)
    name = rng.choice(["f", "func_80001000", "g"])
    order = re.findall(r"\(\?P<(\w+)>", shape.pattern)
    pool = IDS[:]
    rng.shuffle(pool)
    roles = {r: pool.pop() for r in order}
    if rng.random() < .05:
        roles[order[-1]] = roles[order[0]]
    # the template text, read back from the module's source of truth
    tpl = TPL[shape is module._HALFWORDS and "h" or shape is module._WORDS and "w" or "m"]
    body = " ".join(tpl.split())
    for r in sorted(roles, key=len, reverse=True):
        body = body.replace("@" + r, roles[r])
    if shape is module._MATRIX:
        params = f"f32 *{roles['source']}, void *{roles['destination']}"
    else:
        params = f"void *{roles['base']}"
    if rng.random() < .03:
        params = params.replace("void", "s32", 1)
    pad = rng.choice(["", "", "\n    "])
    source = f"{rng.choice(['', 'extern int x;' + chr(10)])}void {name}({params}) {{{pad}{body}\n}}\n"
    source = common.mutate(rng, source, SRC_EDITS, (0, 0, 0, 0, 1))
    header = rng.choice(["", "", "", f"void {name}(void);", "int __m2c_step_a;", "s32 q;"])
    return [source, name, asm, header]


TPL = {
    "h": '''
    s32 @count; void *@cursor; @cursor = @base; @count = 0;
    do { @count += 4;
    M2C_FIELD(@cursor, s16 *, 2) = 0; M2C_FIELD(@cursor, s16 *, 4) = 0; M2C_FIELD(@cursor, s16 *, 6) = 0;
    @cursor += 8; M2C_FIELD(@cursor, s16 *, -8) = 0; } while (@count != 8);
''',
    "w": '''
    s32 @count; void *@cursor;
    M2C_FIELD(@base, s8 *, 0x99) = 1; M2C_FIELD(@base, s32 *, 0x38) = 0; M2C_FIELD(@base, s32 *, 0x3C) = 0;
    @cursor = @base + 8; @count = 2;
    do { @count += 4; M2C_FIELD(@cursor, s32 *, 0x38) = 0; M2C_FIELD(@cursor, s32 *, 0x3C) = 0;
    M2C_FIELD(@cursor, s32 *, 0x40) = 0; M2C_FIELD(@cursor, s32 *, 0x44) = 0;
    @cursor += 0x10; } while (@count != 0xE);
''',
    "m": '''
    f32 *@from; f32 *@fromrow; f32 @value; s32 @row; s32 @column; void *@to; void *@torow;
    @row = 0; @torow = @destination; @fromrow = @source;
    do { @column = 0; @to = @torow; @from = @fromrow;
    @loop: @value = *@from; @column += 1; @to += 4; @from += 4; M2C_FIELD(@to, f32 *, -4) = @value;
    if (@column != 3) { goto @loop; }
    @row += 1; @torow += 0x10; @fromrow += 0x10; } while (@row != 3);
''',
}

IDS += ["from_", "torow", "val", "row", "col", "to_", "src", "dst"]


def applies_args(rng):
    return [asm_for(rng)[3]]


FUNCTIONS = {"ido_strided_cursor.applies": applies_args, "ido_strided_cursor.rewrite": args}
