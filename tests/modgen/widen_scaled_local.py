"""Generators for widen_scaled_local (tests/module_diff.py): a short size selected by a flag, scaled by a shift the target does not truncate."""
from . import common


def case(rng):
    low = rng.choice(["10", "0x10", "100", "1000", "0x7fff", "32768", "7", "20000", "0x0"])
    high = rng.choice(["20", "0x20", "200", "2000", "3000", "16", "32767", "40000"])
    factor = rng.choice(["2", "4", "8", "16", "0x10", "3", "1", "64", "0x8", "1024", "32", "256", "0x100"])
    if rng.random() < .8:  # reach the product range 32768..0x7fffffff
        high = rng.choice(["2000", "3000", "0x2000", "20000", "0x7fff", "12000", "5000"])
        factor = rng.choice(["16", "32", "64", "0x10", "256", "8", "4", "0x100", "1024"])
        low = rng.choice(["10", "0x10", "100", "1000", "3000", "7", "0x7fff"])
    v = rng.choice(["size", "n", "len"])
    flag = rng.choice(["flag", "arg1", "v"])
    typ = rng.choice(["s16", "short", "s16", "s16", "short", "s32", "u16"])
    decl = f"    {typ} {v};\n" if rng.random() < .9 else ""
    gap = f"    use({v});\n" if rng.random() < .1 else ""
    sel = f"    {v} = {low};{rng.choice([chr(10) + '    ', ' '])}if ({flag} != 0) {{ {v} = {high}; }}\n    {v} *= {factor};\n"
    tail = rng.choice([f"    func({v});\n", f"    x = {v} + 1;\n", f"    {v} = 3;\n    func({v});\n", f"    p = &{v};\n    f({v});\n", "    return;\n",
                       f"    alloc({v}, {v});\n", f"    {v}++;\n    g({v});\n"])
    src = f"void fn(s32 {flag}) {{\n{decl}{gap}{sel}{tail}}}\n"
    if rng.random() < .1:
        src = common.c_text(rng, 4) + src
    return src, low, high, factor


def asm_for(rng, high, factor):
    try:
        h = int(high, 0)
        shift = int(factor, 0).bit_length() - 1
    except ValueError:
        h, shift = 1, 1
    hv = rng.choice([str(h), hex(h), "0x%08x" % h, hex(h).upper().replace("0X", "0x")])
    sv = rng.choice([str(shift), hex(shift), "0x0%x" % shift])
    reg = rng.choice(["$v0", "$a0", "$t1"])
    reg2 = reg if rng.random() < .85 else "$v1"
    mid = rng.choice(["", ".L80001234:\n", "  .L1:\n"])
    junk = rng.choice(["", "/* 1234 80001234 */ ", "glabel f\n"])
    sep = rng.choice(["\n", "\n  ", " \n"])
    return f"{junk}addiu {reg}, $zero, {hv}{sep}{mid}sll {reg}, {reg2}, {sv}\n"


def variants(rng):
    src, low, high, factor = case(rng)
    asm = asm_for(rng, high, factor) if rng.random() < .9 else common.c_text(rng, 5)
    arch = "mips" if rng.random() < .93 else rng.choice([None, "arm", "ppc"])
    return [src, "fn", arch, asm, rng.choice(["", "typedef int s32;", "s32 __repair_scaled_size;"])]


FUNCTIONS = {"widen_scaled_local.variants": variants}
