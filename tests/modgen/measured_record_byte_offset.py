"""Generators for measured_record_byte_offset (tests/module_diff.py): the module's own witness, with breaks."""

TARGET = ['sll $v1, $s0, 1', 'addu $v1, $v1, $s0', 'sll $v1, $v1, 5',
          'addu $v1, $v1, $s0', 'sll $v1, $v1, 2', 'lui $a0, %hi(base)',
          'addiu $a0, $a0, %lo(base)', 'addu $a0, $v1, $a0', 'lui $at, %hi(result)',
          'addu $at, $at, $v1', 'sw $v0, %lo(result)($at)']


def variants(rng):
    base, out = rng.choice([("base", "result"), ("tbl", "dst"), ("a", "b")])
    index, off, obj = rng.choice([("index", "offset", "object"), ("i", "o", "obj")])
    alloc = rng.choice(["alloc(0, 0, &heap, 1, size)"] * 6 + ["alloc( 1 )", "make()", "alloc(x;y)"])
    middle = rng.choice(["\n    M2C_FIELD(object, M2C_UNK **, 0xC) = &heap;\n    ", "\n    ", " "] * 3 + ["\n    " + index + " = 3;\n    ",
                         "\n    " + index + "++;\n    ", "\n    // c\n    "])
    body = f"    s32 {off};{middle}{off} = {index} * 0x184;\n    *(&{out} + {off}) = {alloc};\n    initialize({off} + &{base}, {obj});\n"
    if rng.random() < .1:
        body += f"    {off} = 1;\n"
    ext = "".join(f"extern {rng.choice(['M2C_UNK'] * 12 + ['volatile M2C_UNK', 'int'])} {s};\n" for s in (base, out) if rng.random() < .93)
    sig = rng.choice([f"void setup(void *{obj}, s32 size, s32 {index})"] * 8 + [f"void setup(void *{obj}, s32 size, s32 z)", f"s32 setup(void *{obj}, s32 size, s32 {index})"])
    source = ext + sig + " {\n" + body + "}\n"
    if rng.random() < .05:
        source = source.replace("}\n", "", 1)
    tgt = [t.replace("base", "tbl" if base == "tbl" else base).replace("result", out) for t in TARGET]
    tgt = [t.replace("%hi(" + base + ")", "%hi(" + base + ")") for t in tgt]
    if rng.random() < .15:
        tgt = [t.replace(out, "other") if "at" in t and rng.random() < .5 else t for t in tgt]
    if base != "base":
        tgt = [t.replace("base", base) for t in tgt]
    if rng.random() < .1:
        tgt = tgt[:5] + ["nop"] + tgt[5:]
    if rng.random() < .1:
        tgt = [t.replace("$v1, $s0, 1", "$v1, $s0, 0x1") for t in tgt]
    count = rng.choice([30, 30, 30, 25, 50, 24, 51, 40])
    rows = []
    for i in range(count):
        left = tgt[i] if i < len(tgt) else rng.choice(["nop", "", "addiu $a0, $a0, 0x10", "li $v0, -0x8"])
        right = rng.choice(["sll $s0, $s0, 4", "sll $s0, $s0, 4"]) if i == 0 and rng.random() < .9 else rng.choice(["nop", "", "lw $v0, 0x1F($a0)"])
        rows.append([rng.choice(["r", "i", ""]), left, right])
    name = "setup" if rng.random() < .95 else "missing"
    return [source, name, rng.choice(["", "", "int h;"]), rows]


FUNCTIONS = {"measured_record_byte_offset.variants": variants}
