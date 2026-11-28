"""Generators for struct_retype_raw_offsets: raw M2C_FIELD accesses of one or two pointers, with a global and stores, odd offsets and types."""
from . import common

TYPES = ["s32", "u32", "f32", "s16", "u16", "u8", "s8", "void *", "void **", "M2C_UNK", "const s32", "Fn", "Fn *", "struct X", "s32 *", "char", "double", "short"]
OFFS = ["0x10", "0x14", "0x12", "0x11", "0x1C", "0x20", "0x0", "0x4", "16", "0x18", "0X24", "0x1c"]


def access(rng, p):
    return f"M2C_FIELD({p}, {rng.choice(TYPES)} *, {rng.choice(OFFS)})"


def generate(rng):
    ps = rng.sample(["arg0", "arg1", "p"], rng.randint(1, 2))
    stmts = []
    for _ in range(rng.randint(2, 7)):
        p = rng.choice(ps)
        a = access(rng, p)
        stmts.append(rng.choice([f"{a} = 3;", f"x = {a};", f"D_80001234 = {a};", f"{a} += 1;", f"{a} == 2;", f"gThing = {a} + {access(rng, p)};",
                                 f"y = &{p};", f"{a} = other;", f"foo({a});"]))
    if rng.random() < .04:
        stmts.append(f"M2C_FIELD(arg0, s32 *, 010) = 1;")
    if rng.random() < .15:
        stmts.append(rng.choice(["volatile int q;", "asm(\"nop\");", common.c_text(rng, 3)]))
    glob = rng.choice(["extern s32 D_80001234;\n", "extern s32 gThing;\n", "extern s32 g;\n", ""])
    td = rng.choice(["", "typedef void (*Fn)(void *);\n", "typedef void (* Fn )(void *);\n"])
    pre = rng.choice(["", f"typedef struct {{ int a; }} PtrRec_{ps[0]};\n"]) if rng.random() < .1 else ""
    src = f"{pre}{td}{glob}void upd(void *{', void *'.join(ps)}, void *other) {{\n    " + "\n    ".join(stmts) + "\n}\n"
    return [src, rng.choice(["upd"] * 9 + ["nope"])]


FUNCTIONS = {"struct_retype_raw_offsets.variants": generate}
