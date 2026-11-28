"""Generators for offset_symbol_split (tests/module_diff.py): accesses off one byte symbol, with matching `%lo(SYM + off)($at)` assembly."""
from . import common

NAME = "func_80001000"
SYM = "D_800A1000"


def access(rng, sym, off, ty):
    o = rng.choice([hex(off), str(off), hex(off).upper().replace("0X", "0x")])
    return rng.choice([
        f"*({ty} *) ({sym} + {o}) = 0;",
        f"*(({ty} *) (((u8 *) {sym}) + {o})) = x;",
        f"*(({ty} *) ((u8 *) {sym}) + {o}) = x;" if False else f"y = *({ty} *) ((u8 *) {sym}) + {o};",
        f"M2C_FIELD({sym}, {ty} *, {o}) = 1;",
        f"*({ty} *) ((u8 *) {sym} + {o}) = 2;",
        f"{sym}[{o}] = 3;",
    ])


def variants(rng):
    offs = sorted(rng.sample([0x8C6, 0x8C8, 0x8CA, 0x8CC, 0x10, 0x14, 0x20], rng.randint(1, 5)))
    tys = [rng.choice(["s16", "u16", "s32", "u8", "f32"]) if rng.random() < .8 else "s16" for _ in offs]
    lines = [access(rng, SYM if rng.random() < .9 else "D_800A2000", o, t) for o, t in zip(offs, tys)]
    decl = rng.choice(["", f"extern u8 {SYM}[];\n", f"extern s8 {SYM}[];\n", f"extern volatile u8 {SYM}[];\n", f"extern u32 {SYM}[];\n"])
    pre = ""
    if rng.random() < .15:
        pre = f"extern s16 D_{0x800A1000 + offs[0]:08X};\n"
    if rng.random() < .05:
        pre = f"extern s32 D_{0x800A1000 + offs[0]:08X};\n"
    src = "%s%svoid %s(void) {\n    %s\n}\n" % (decl, pre, NAME, "\n    ".join(lines))
    asm_rows = []
    for o in offs:
        if rng.random() < .85:
            asm_rows.append(f"lui $at, %hi({SYM} + {rng.choice([hex(o), str(o)])})\nsh $v0, %lo({SYM} + {rng.choice([hex(o), str(o)])})($at)")
    if rng.random() < .03:
        asm_rows.append(f"sh $v0, %lo({SYM} + 08)($at)")
    asm = "\n".join(asm_rows)
    if rng.random() < .1:
        src += common.c_text(rng, 3)
    return [src, NAME if rng.random() < .96 else "zz", asm if rng.random() < .95 else ""]


FUNCTIONS = {"offset_symbol_split.variants": variants}
