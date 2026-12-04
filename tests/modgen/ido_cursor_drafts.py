"""Generators for ido_cursor_drafts.variants: the three IDO shapes (signed halfword cursor, variable-width cursor, biased byte copy) as
spimdisasm listings and m2c C built from the module's templates, mutated."""
import re

from decomprepair import ido_cursor_drafts as module

from . import common

IDS = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "x", "y", "z"]
KEYS = list(module._SHAPES)
TEMPLATES = {
    0: '''
    void *@original; void *@next;
    @original = *@cursor; @next = @original + 1;
    *@cursor = @next; *@cursor = @next + 1;
    return (s16) (M2C_FIELD(@original, u8 *, 1) | (s16) (M2C_FIELD(@original, u8 *, 0) << 8));
''',
    1: '''
    u8 @value; void *@next; void *@original;
    @original = *@cursor; @value = M2C_FIELD(@original, u8 *, 0);
    @next = @original + 1; *@cursor = @next;
    if (@value & 0x80) {
        @value = (M2C_FIELD(@original, u8 *, 1) | ((@value << 8) & 0x7F00)) & 0xFFFF;
        *@cursor = @next + 1;
    }
    return @value;
''',
    2: '''
    s32 @index; u8 *@input; void *@next;
    M2C_FIELD(@out, s8 *, 0) = @first;
    M2C_FIELD(@out, s8 *, 1) = @second;
    @index = 0; @next = @out; @input = @bytes;
    do {
        @index += 1; @next += 1;
        M2C_FIELD(@next, s8 *, 1) = (s8) (*@input - 0x61);
        @input += 1;
    } while (@index != 3);
    M2C_FIELD(@out, s8 *, 5) = (s8) @lastfirst;
    M2C_FIELD(@out, s8 *, 6) = (s8) @lastsecond;
    M2C_FIELD(@out, s8 *, 7) = (s8) @lastthird;
''',
}
ASM_EDITS = [("$zero", "$0"), ("addiu $t6, $a1, 1", "addiu $t6, $a1, 0x1"), ("128", "0x80"), ("-97", "-0x61"), (".Lexit", ".Lx"), (".Lloop", ".Ly"), ("nop", "nop\nnop"),
             ("move $v0, $zero", "or $v0, $zero, $zero"), ("move $a1, $v1", "addu $a1, $v1, $zero"), ("32512", "0x7F00"), ("sb $t1, 7", "sb $t1, 8"), ("sra", "srl"), ("jr $ra", "jr $ra\nnop")]
SRC_EDITS = [("M2C_FIELD", "FIELD"), (" = 0;", " = 1;"), ("void ", "int ")]


def listing(rng, key):
    lines = []
    label = None
    for i, line in enumerate(key.split("\n")):
        if ".L" in line:
            label = line[line.index(".L"):]
        lines.append(f"/* {i * 4:04X} {0x80001000 + i * 4:08X} {rng.randint(0, 2**32 - 1):08X} */  {line}")
    if label:
        pos = {".Lexit": 14, ".Lloop": 6}[label]
        lines.insert(pos if label == ".Lexit" else 19 - 6 + 6 if False else pos + 0, f"{label}:")
        # the label sits before the instruction the branch targets (index in the instruction list)
    return "\n".join(lines) + "\n"


def args(rng):
    k = rng.randrange(3)
    key = KEYS[k]
    asm = listing(rng, key)
    asm = common.mutate(rng, asm, ASM_EDITS, (0, 0, 0, 1, 1))
    name = rng.choice(["f", "func_80001000", "g"])
    shape = module._SHAPES[key][0]
    order = re.findall(r"\(\?P<(\w+)>", shape.pattern)
    pool = IDS[:]
    rng.shuffle(pool)
    roles = {r: pool.pop() for r in order}
    if rng.random() < .05:
        roles[order[-1]] = roles[order[0]]
    body = " ".join(TEMPLATES[k].split())
    for r in sorted(roles, key=len, reverse=True):
        body = body.replace("@" + r, roles[r])
    if k == 2:
        ret, params = "void", f"void *{roles['out']}, s8 {roles['first']}, s8 {roles['second']}, u8 *{roles['bytes']}, s32 {roles['lastfirst']}, s32 {roles['lastsecond']}, s32 {roles['lastthird']}"
    else:
        ret, params = ("u8" if k == 1 else "s16"), f"void **{roles['cursor']}"
    if rng.random() < .04:
        params = params.replace("void", "s32", 1)
    source = f"{ret} {name}({params}) {{\n{body}\n}}\n"
    source = common.mutate(rng, source, SRC_EDITS, (0, 0, 0, 0, 1))
    header = rng.choice(["", "", "", f"void {name}(void);", "int __repair_value;"])
    return [source if rng.random() > .02 else "", name, asm if rng.random() > .03 else None, header]


FUNCTIONS = {"ido_cursor_drafts.variants": args}
