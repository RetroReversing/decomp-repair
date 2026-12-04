"""Generators for ido_typed_loops: the three IDO typed-loop shapes (reciprocal matrix, virtual visitor, record copy) as target assembly
(with label lines) and m2c C built from the module's templates, mutated."""
import re

from decomprepair import ido_typed_loops as module

from . import common

IDS = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "x", "y", "z", "src", "dst", "val", "row", "col"]
KEYS = list(module._TARGETS)
TEMPLATES = {
    0: '''
    f32 *@src; f32 @value; s32 @index; void *@dst;
    @src = @source; @index = 0; @dst = @destination;
    do { @index += 1; @dst += 0x10; @value = 1.0f / *@src; @src += 0x10;
    M2C_FIELD(@dst, f32 *, -0x10) = @value;
    M2C_FIELD(@dst, f32 *, -0xC) = (f32) (1.0f / M2C_FIELD(@src, f32 *, -0xC));
    M2C_FIELD(@dst, f32 *, -8) = (f32) (1.0f / M2C_FIELD(@src, f32 *, -8));
    M2C_FIELD(@dst, f32 *, -4) = (f32) (1.0f / M2C_FIELD(@src, f32 *, -4)); } while (@index != 4);
''',
    1: '''
    s32 @index; void **@object; void *@table; void *@cursor;
    @index = 0; @cursor = @base;
    if (M2C_FIELD(@base, s32 *, 0x120) > 0) {
    do { @object = M2C_FIELD(@cursor, void ***, 0x134); @table = *@object;
    M2C_FIELD(@table, M2C_UNK (**)(void *), 0xC)(M2C_FIELD(@table, s16 *, 8) + @object);
    @index += 1; @cursor += 4; } while (@index < M2C_FIELD(@base, s32 *, 0x120)); }
''',
    2: '''
    s32 @scale; s32 @index; u8 *@read; void *@dstoff; void *@srcoff; void *@write;
    M2C_FIELD(@dst, s32 *, 0) = (s32) (@tag & 0xFF);
    @index = 0; @write = @dst; @read = @text;
    do { @index += 1; @write += 1; M2C_FIELD(@write, s8 *, 4) = (s8) (*@read - 0x61); @read += 1; }
    while (@index != 3);
    @scale = 1 * 4; @srcoff = @src + @scale;
    M2C_FIELD(@dst, s32 *, 8) = (s32) M2C_FIELD(@src, s32 *, 4);
    @dstoff = @dst + @scale;
    M2C_FIELD(@dstoff, s32 *, 8) = (s32) M2C_FIELD(@srcoff, s32 *, 4);
    M2C_FIELD(@dstoff, s32 *, 0xC) = (s32) M2C_FIELD(@srcoff, s32 *, 8);
    M2C_FIELD(@dstoff, s32 *, 0x10) = (s32) M2C_FIELD(@srcoff, s32 *, 0xC);
    M2C_FIELD(@dstoff, s32 *, 0x14) = (s32) M2C_FIELD(@srcoff, s32 *, 0x10);
    M2C_FIELD(@dst, s8 *, 4) = 5; M2C_FIELD(@dst, s32 *, 0x1C) = (s32) M2C_FIELD(@src, s32 *, 0);
''',
}
ASM_EDITS = [("$zero", "$0"), ("addiu $v0, $v0, 1", "addiu $v0, $v0, 0x1"), ("-16($v1)", "-0x10($v1)"), ("255", "0xFF"), ("-40", "-0x28"), ("nop", "nop\nnop"), ("jr $ra", "jr $v0"),
             ("bnel", "bne"), ("lbu", "lb"), ("div.s", "mul.s"), ("288", "0x120"), ("sw $ra, 36($sp)", "sw $ra, 40($sp)")]
SRC_EDITS = [("M2C_FIELD", "FIELD"), ("f32 *", "s32 *"), ("do {", "do {  "), ("void ", "int ")]


def asm_for(rng):
    k = rng.randrange(3)
    key = KEYS[k]
    labels = {}
    out = []
    for line in key.split("\n"):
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
    return k, key, common.mutate(rng, asm, ASM_EDITS, (0, 0, 0, 1, 1, 2))


def args(rng):
    k, key, asm = asm_for(rng)
    name = rng.choice(["f", "func_80001000", "g"])
    shape = module._TARGETS[key][1]
    order = re.findall(r"\(\?P<(\w+)>", shape.pattern)
    pool = IDS[:]
    rng.shuffle(pool)
    roles = {r: pool.pop() for r in order}
    body = " ".join(TEMPLATES[k].split())
    for r in sorted(roles, key=len, reverse=True):
        body = body.replace("@" + r, roles[r])
    ps = {0: ("source", "destination"), 1: ("base",), 2: ("dst", "tag", "text", "src")}[k]
    types = {0: ("f32 *", "void *"), 1: ("void *",), 2: ("void *", "s32 ", "u8 *", "void *")}[k]
    params = ", ".join(t + roles[p] for t, p in zip(types, ps))
    if rng.random() < .05:
        params = params.replace("void", "s32", 1)
    source = f"{rng.choice(['', 'extern int x;' + chr(10)])}void {name}({params}) {{\n{body}\n}}\n"
    source = common.mutate(rng, source, SRC_EDITS, (0, 0, 0, 0, 1))
    header = rng.choice(["", "", "", f"void {name}(void);", "int _m2c_typed_q;"])
    return [source, name, asm, header]


FUNCTIONS = {"ido_typed_loops.applies": lambda rng: [asm_for(rng)[2]], "ido_typed_loops.variants": args}
