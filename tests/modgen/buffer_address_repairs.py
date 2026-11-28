"""Generators for buffer_address_repairs (tests/module_diff.py)."""
from . import common
from .sdk_io_repairs import make_asm, word
from .wave3_m_common import func


def addr_asm(rng, targets):
    """lui + addiu/ori pairs building each address, with occasional breakers."""
    words = []
    for value in targets:
        hi, lo = value >> 16, value & 0xFFFF
        op = rng.choice([13, 9])
        if op == 9 and lo >= 0x8000:
            hi = (hi + 1) & 0xFFFF
        reg = rng.choice([4, 8, 9])
        words.append(word(15, 0, reg, hi))
        for _ in range(rng.choice([0, 0, 1, 2, 3])):
            words.append(word(rng.choice([35, 43, 8, 0]), rng.choice([2, 3]), rng.choice([2, 3]), 4))
        words.append(word(op, reg, rng.choice([reg, 5]), lo))
    out = []
    for i, w in enumerate(words):
        out.append(f"/* {i * 4:X} {0x80000000 + i * 4:X} {w:08X} */ nop")
    return "\n".join(out)


def variants(rng):
    addrs = [rng.choice([0x80100000, 0x8012A340, 0x80000FF0, 0x8000D800, 0x9FFF0010, 0x80010800]) for _ in range(rng.randint(1, 3))]
    header = []
    lines = []
    for a in addrs:
        sym = f"D_{a:08X}" if rng.random() < .9 else f"D_{a:08x}"
        t = rng.choice(["u8", "s8", "char", "unsigned char", "const u8", "signed  char", "u32"])
        n = rng.choice(["", "", "4", " 16 "])
        if rng.random() < .85:
            header.append(f"extern {t} {sym}[{n}];")
        cast = rng.choice(["(void *)", "(u8 *)", "( char * )", "(s8*)", "(u32 *)", "(unsigned char *)"])
        lit = rng.choice([f"0x{a:08X}", f"0x{a:x}", f"0X{a:08x}", f"0x{a:X}", f"0x{a + 4:x}"])
        lines.append(rng.choice([
            f"func_80002000({cast}{lit});", f"p = {cast}{lit};", f"x = *{cast}{lit};",
            f"x = * {cast}{lit};", f"memcpy({cast}{lit}, q, 4);", f"{cast}{lit} + 1;",
            f"{cast}{lit}; y = {cast}{lit}; z = {cast}{lit};"]))
        if rng.random() < .15:
            lines.append(f"u8 *{sym};" if rng.random() < .5 else f"int {sym};")
    src = func(rng, "    " + "\n    ".join(lines + ([common.c_text(rng, 1)] if rng.random() < .1 else [])))
    asm = addr_asm(rng, [a for a in addrs if rng.random() < .8])
    if rng.random() < .05:
        asm = None
    arch = "mips" if rng.random() < .93 else rng.choice(["arm", None])
    hdr = "\n".join(header)
    if rng.random() < .5:
        return [hdr + "\n" + src, "func_80001234", arch, asm, ""]
    return [src, "func_80001234" if rng.random() < .95 else "x", arch, asm, hdr]


FUNCTIONS = {
    "buffer_address_repairs.variants": variants,
    "buffer_address_repairs.addresses": lambda rng: [addr_asm(rng, [rng.choice([0x80100000, 0x8012A340, 0xA0100000, 0x7FFF0000, 0x80008000]) for _ in range(rng.randint(0, 3))])],
}
