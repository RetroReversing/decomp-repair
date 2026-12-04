"""Generators for frame_padding_repairs: target assembly with a frame, saves and argument stores; sources with and without `volatile` scratch locals and declaration blocks."""
import random

from . import common

OFFSETS = ["0x10", "0x14", "0x18", "0x20", "0x1C", "0x24", "0x28", "12", "16", "24", "32", "0x30", "0x38", "0x2C"]
REGS = ["$s0", "$s1", "$ra", "$s2", "$fp", "$f20", "$s8", "$t0"]


def asm_text(rng):
    lines = [f"addiu $sp, $sp, -0x{rng.choice([0x20, 0x28, 0x30, 0x38, 0x48, 0x58, 0x70, 0xB0]):X}"] if rng.random() < .95 else ["nop"]
    for _ in range(rng.randint(0, 4)):
        lines.append(f"{rng.choice(['sw', 'sd', 'swc1', 'sdc1', 'sw'])} {rng.choice(REGS)}, {rng.choice(OFFSETS)}($sp)")
    for _ in range(rng.randint(0, 2)):
        lines.append(f"{rng.choice(['sw', 'sh', 'sb'])} $a{rng.randint(0, 3)}, {rng.choice(OFFSETS)}($sp)")
    if rng.random() < .6:
        lines.append(rng.choice(["jal func_80001000", "jalr $t9", "jr $ra"]))
    return "\n".join(lines) + "\n"


def asm_arg(rng):
    return None if rng.random() < .03 else asm_text(rng)


DECLS = ["    s32 a;", "    s32 *p;", "    u8 buf[16];", "    volatile s32 v;", "    volatile u8 pad[4];", "    volatile u64 scratch;", "    s32 sp18;", "    u32 x, y;",
         "    f32 f;", "    struct S *s;", "    volatile int w;", "    volatile u32 unused[8];", "    volatile s32 used;", "    s16 h = 3;", "    unsigned char c[4];"]
BODIES = ["    a = 1;", "    return used;", "    used = 2;", "    return g(a);", "    if (a) { return 1; }", "    v = 1;", "    for (;;) {}", "    # x"]


def source(rng):
    clean = rng.random() < .6
    name = rng.choice(["f"] * 9 + ["Foo::bar"]) if not clean else "f"
    decls = [d for d in DECLS if rng.random() < .35 and not (clean and ("volatile" in d or "sp18" in d))]
    body = [b for b in BODIES if rng.random() < .3 and not (clean and ("#" in b or "v =" in b or "used" in b))]
    pre = rng.choice(["", "", "s32 g();\n", "#define X 1\n"]) if not clean else rng.choice(["", "s32 g();\n"])
    return f"{pre}void {name}(s32 arg0) {{\n" + "\n".join(decls + ([""] if decls else []) + body) + "\n}\n", name


def pick_name(rng, name):
    return name if rng.random() < .95 else "missing"


def variants_args(rng):
    src, name = source(rng)
    return [src, pick_name(rng, name), asm_arg(rng)]


def drop_args(rng):
    src, name = source(rng)
    return [src, pick_name(rng, name)]


def positioned_args(rng):
    src, name = source(rng)
    return [src, pick_name(rng, name), rng.choice([0, 4, 4, 8, 8, 12, 16, 20, 32, 36, 6, -4])]


def forwarded_args(rng):
    src, name = source(rng)
    return [src, name, "", [[" ", "a", "a"]], asm_text(rng), 8]


FUNCTIONS = {"frame_padding_repairs.padding": lambda rng: [asm_arg(rng)],
             "frame_padding_repairs.variants": variants_args,
             "frame_padding_repairs.drop_variants": drop_args,
             "frame_padding_repairs.shrink_variants": drop_args,
             "frame_padding_repairs.positioned_variants": positioned_args}
