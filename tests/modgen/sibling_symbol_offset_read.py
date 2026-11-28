"""Generators for sibling_symbol_offset_read (tests/module_diff.py): a `do { } while (temp < G)` loop and assembly that loads at a negative offset from `%lo(H)`."""


OPS = {"lw": ["s32", "u32", "int"], "lh": ["s16", "short"], "lhu": ["u16"], "lb": ["s8", "char"], "lbu": ["u8"]}


def asm_text(rng, h, op):
    reg = rng.choice(["$t0", "$t1", "$a2"])
    lines = [f"/* 1 */ lui {reg}, %hi({h})", f"/* 2 */ addiu {reg}, {reg}, %lo({h})"]
    if rng.random() < .15:
        lines.append(f"/* 3 */ {rng.choice(['move', 'lw', 'addu'])} {reg}, $a0")
    off = rng.choice(["-0xc", "-12", "-0x4", "-2", "-1", "-0x8", "-0X10", "-6"] * 6 + ["-08"])
    lines.append(f"/* 4 */ {op} $a1, {off}({reg})")
    if rng.random() < .3:
        lines.append(f"/* 5 */ {op} $a3, {rng.choice(['-0xc', '-4'])}({reg})")
    out = "\n".join(lines)
    return out if rng.random() < .95 else ""


def args(rng):
    name = rng.choice(["f"] * 9 + ["a::b"])
    types = ["s32", "u32", "int", "s16", "u16", "short", "u8", "s8", "char"]
    h = rng.choice(["gVisibleSaveSlotCount", "gH"])
    g = rng.choice(["gSaveTotalSlots", "gTotal"])
    op = rng.choice(["lw", "lw", "lh", "lhu", "lb", "lbu"])
    ext = f"extern {rng.choice(types)} {h};\nextern {rng.choice(OPS[op] if rng.random() < .85 else types)} {g};\n"
    if rng.random() < .1:
        ext += f"extern s32 {g};\n"
    second = rng.choice(["", "", "off", "limit"])
    decl = "    volatile s32 *count = &" + h + ";\n" if rng.random() < .85 else ""
    decl += "    s32 temp;\n" if rng.random() < .8 else ""
    step = rng.choice(["temp += 1;"] * 3 + ["temp++;", "++temp;", "temp = 2;", ""])
    extra = f" {second} += 0x1A0;" if second and rng.random() < .8 else ""
    cond = rng.choice([f"temp < {g}"] * 6 + [f"temp < {g} + {g}", f"temp < {g} && x", f"temp < x", f"(temp = {g}) > 0"])
    loop = rng.choice([f"    do {{\n        work(temp);\n        {step}{extra}\n    }} while ({cond});\n"] * 4 + [f"    do {{ {g}++; {step} }} while ({cond});\n"])
    src = ext + f"void {name}(void) {{\n{decl}{loop}}}\n"
    return [src, name if rng.random() < .95 else "zz", asm_text(rng, h, op)]


FUNCTIONS = {"sibling_symbol_offset_read.variants": args}
