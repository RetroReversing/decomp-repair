"""Generators for mmio_repairs (tests/module_diff.py): MIPS functions touching KSEG1 registers."""
from . import common

LIT_TYPES = ["s32", "u8", "u16", "s16", "u32", "s8", "unsigned int", "unsigned  short", "char", "int", "short", "unsigned char", "float", "unsigned\tint"]
ADDRS = ["0xA4040010", "0xA4600000", "0xBFC007FC", "0xB0000000", "0xC0000000", "0x9FFFFFFF", "0x80000400", "0xa4300008", "0xA4"]
DECL_TYPES = ["vu8", "vu16", "vu32", "volatile  unsigned   int", "volatile char", "volatile short", "volatile unsigned short", "u32", "volatile float"]
DECL_ADDRS = ["A4040010", "B0000008", "a4600000", "80000400", "C0000000", "BFFFFFFF", "A0000000"]


def variants(rng):
    decls, uses = [], []
    for _ in range(rng.randint(0, 3)):
        a = rng.choice(DECL_ADDRS)
        decls.append(f"extern {rng.choice(DECL_TYPES)} D_{a};")
        uses.append(rng.choice([f"D_{a} = 1;", f"D_{a}=2;", f"x = D_{a};", f"D_{a} == 3;", f"&D_{a};", f"p = &D_{a};", f"y.D_{a} = 1;", f"D_{a}  = D_{a} | 1;"]))
    for _ in range(rng.randint(0, 3)):
        t = rng.choice(LIT_TYPES)
        a = rng.choice(ADDRS)
        sp = rng.choice(["", " "])
        uses.append(rng.choice([f"*({t} *){a} = 1;", f"x = *({t}{sp}*){a};", f"*( {t} * ){a}|=2;", f"v = *({t} *){a}x;", f"w = *({t} **){a};"]))
    for _ in range(rng.randint(0, 2)):
        uses.append(common.c_text(rng, 3).replace("\n", " "))
    rng.shuffle(uses)
    hdr = rng.choice(["", "", "#if 1\n", "/* x */\n"])
    src = "\n".join(decls) + "\n" + hdr + "void func_80001000(void) {\n" + "\n".join("    " + u for u in uses) + "\n}\n"
    if rng.random() < .1:
        src = src.replace("    ", "    #if 1\n    ", 1)
    arch = rng.choice(["mips"] * 8 + ["x86", None, "ppc"])
    return [src, rng.choice(["func_80001000"] * 9 + ["nope"]), arch]


FUNCTIONS = {"mmio_repairs.variants": variants}
