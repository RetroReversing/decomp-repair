"""Generators for magic_high_divide: m2c's MULT_HI shapes (signed, top-bit, unsigned, 33-bit) with spoilers."""
from . import common

MAGICS = [("0x80010003", 14, "MULT_HI", True), ("0x2AAAAAAB", 2, "MULT_HI", False), ("0x66666667", 1, "MULT_HI", False),
          ("0x92492493", 2, "MULT_HI", True), ("0xCCCCCCCD", 3, "MULTU_HI", False), ("0x24924925", 2, "MULTU_HI", False),
          ("0x12345", 2, "MULTU_HI", False), ("0x55555556", 0, "MULT_HI", False), ("010", 2, "MULT_HI", False)]


def expr(rng, x):
    magic, sh, kind, top = rng.choice(MAGICS)
    sh = sh + rng.choice([0, 0, 0, 1])
    hi = f"{kind}({x}, {magic})"
    shape = rng.random()
    if kind == "MULTU_HI":
        if shape < .5:
            return f"(u32) {hi} >> {hex(sh)}"
        return f"(((u32) ({x} - {hi}) >> 1) + {hi}) >> {sh}"
    sign = rng.choice([f"({x} >> 0x1F)", f"({x} >> 31)", f"({x} >> 3)"])
    if top:
        return f"((s32) ({hi} + {x}) >> {hex(sh)}) - {sign}"
    if shape < .15:
        return f"((u32) {x} >> 31) + (({hi} >> {sh}))"
    return f"({hi} >> {sh}) - {sign}"


def variants(rng):
    if rng.random() < .5:
        lines = f"    s32 temp_hi;\n    s32 r;\n    s32 s;\n    temp_hi = MULT_HI(v, 0x80010003);\n    r = ((s32) (temp_hi + v) >> 0xE) - (v >> 0x1F);\n"
        if rng.random() < .5:
            lines += f"    s = {expr(rng, 'w')};\n"
        if rng.random() < .2:
            lines += "    use(temp_hi);\n"
        text = f"void f(s32 v, s32 w)\n{{\n{lines}    use(r, s);\n}}\n"
    else:
        n = rng.randint(1, 3)
        body = "".join(f"    y{i} = {expr(rng, rng.choice(['x', 'z', 'x + 1']))};\n" for i in range(n))
        text = f"void f(s32 x, s32 z)\n{{\n    s32 y0;\n    s32 y1;\n    s32 y2;\n{body}    use(y0);\n}}\n"
    if rng.random() < .05:
        text += common.c_text(rng, 4)
    return [text, rng.choice(["f"] * 15 + ["gone"])]


FUNCTIONS = {"magic_high_divide.variants": variants}
