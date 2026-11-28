"""Generators for stack_object_size_repairs: m2c stack locals `M2C_UNK spNN;` used by address, with prologue assembly."""
from . import common


def asm(rng, frame, saves):
    lines = [rng.choice([f"addiu      $sp, $sp, -0x{frame:X}", f"addiu $sp, $sp, -{frame}"])]
    for reg, off in saves:
        lines.append(f"{rng.choice(['sw', 'sd', 'sdc1', 'sh'])}         ${reg}, {rng.choice([hex(off), str(off)])}($sp)")
    return "\n".join(lines)


def source(rng, offs, kinds):
    decls = "".join(f"    {k} sp{o:X};\n" for o, k in zip(offs, kinds))
    uses = []
    for o in offs:
        for _ in range(rng.randint(1, 4)):
            uses.append(rng.choice([f"g(&sp{o:X}, a);"] * 3 + [f"g(sp{o:X}, a);", f"h(& sp{o:X});", f"x = sp{o:X};", f"sp{o:X} = 3;", f"p->sp{o:X} = 1;"]))
    pad = rng.choice(["", "/* Inferred frame reservation; original purpose unknown. */\nchar __repair_stack_padding[16];\n\n", "    char __repair_stack_padding [8] ;\n"])
    return f"void f(s32 a) {{\n{decls}{pad}    " + "\n    ".join(uses) + "\n}\n"


def gen_asm(rng, offs):
    frame = rng.choice([0x30, 0xA0, 0x228, 0x40])
    saves = [(rng.choice(["ra", "s0", "s1", "fp", "f20", "f30", "v0", "a0", "t0"]), rng.choice([frame - 4, frame - 8, 0x90, 0x58, 0x20, 0x18])) for _ in range(rng.randint(0, 4))]
    text = asm(rng, frame, saves)
    if rng.random() < .1:
        text = common.c_text(rng, 3) + "\n" + text
    if rng.random() < .05:
        text = text.replace("0x", "0", 1)
    return text


def gen(rng):
    offs = sorted(rng.sample([0x10, 0x18, 0x20, 0x50, 0x1C, 0x14, 0x8, 0x30], rng.randint(1, 3)))
    kinds = [rng.choice(["M2C_UNK", "s32", "u8"]) for _ in offs]
    src = source(rng, offs, kinds)
    return [src, rng.choice(["f"] * 9 + ["g"]), gen_asm(rng, offs) if rng.random() < .95 else ""]


def rec_gen(rng):
    kind = rng.choice(["s16", "u8", "s32", "u16", "s8", "u32"])
    off = rng.choice([0x10, 0x14, 0x18, 0x1C, 0x8])
    local = f"sp{off:X}"
    extra = rng.choice(["", "", "", f"    s32 sp{off + 8:X};\n", "    if (k) {\n    s32 sp20;\n    }\n"])
    uses = [f"read(&{local});", f"if ({local} == 3) {{", f"{local} = 4;", "}", f"send(&{local});"]
    for _ in range(rng.randint(0, 2)):
        uses.insert(rng.randrange(len(uses) + 1), rng.choice([f"x = {local}.f;", f"y = p->{local};", f"z = {local};", "}"]))
    src = f"\nvoid f(void) {{\n    {kind} {local};\n{extra}    " + "\n    ".join(uses) + "\n}\n"
    frame = rng.choice([0x28, 0x40, 0x60])
    width = {"s8": 1, "u8": 1, "s16": 2, "u16": 2}.get(kind, 4)
    op = rng.choice({1: ["lbu", "sb"], 2: ["lhu", "sh"], 4: ["lw", "sw"]}[width] if rng.random() < .9 else ["lw", "lbu"])
    lines = [f"addiu $sp, $sp, -{frame}", f"sw $ra, {rng.choice([36, 32, 0x24])}($sp)", f"sw $s0, {rng.choice([32, 0x20, 0x18])}($sp)",
             f"addiu $a0, $sp, {rng.choice([off, hex(off)] * 5 + [off + 2])}", f"{op} $v0, {rng.choice([off, hex(off)])}($sp)"]
    for _ in range(rng.randint(0, 2)):
        lines.append(rng.choice(["jal read", f"addiu $a1, $sp, {off + 8}", f"lw $v0, {off}($sp)"]))
    asm = "\n".join(lines) if rng.random() < .95 else ""
    header = rng.choice([""] * 8 + [f"#define sp{off:X} other", "int __repair_record_bytes;"])
    return [src, rng.choice(["f"] * 9 + ["g"]), asm, header]


FUNCTIONS = {
    "stack_object_size_repairs.saved_floor": lambda rng: [gen_asm(rng, [])],
    "stack_object_size_repairs.variants": gen,
    "stack_object_size_repairs.record_variants": rec_gen,
}
