"""Generators for symbol_row_arrays (tests/module_diff.py): m2c's byte-offset table arithmetic on D_ symbols, 16-bit/32-bit rows and byte tables."""
from . import common


def args(rng):
    base = 0x80100000
    stride = rng.choice([0x12C, 0x12C, 0x40, 0x20, 0x15, 0x10])
    size = rng.choice([2, 2, 4, 1])
    scols = size
    sym = lambda off: f"D_{base + off:08X}"
    decl = [f"extern M2C_UNK {sym(0)};"]
    if rng.random() < .7:
        decl.append(f"extern M2C_UNK {sym(stride)};")
    if rng.random() < .3:
        decl.append(f"extern {rng.choice(['char', 'u8', 's32', 'M2C_UNK'])} {sym(0x300)}{rng.choice(['[]', '', '[4]'])};")
    if rng.random() < .3:
        decl.append(f"extern {rng.choice(['s32', 's16'])} D_800B84C0;")
    lines = []
    for _ in range(rng.randint(1, 4)):
        k = rng.random()
        r = rng.choice(["r", "(arg1 & 0xFF)", "arg1"])
        c = rng.choice(["n", "i", "arg0"])
        cast = rng.choice(["(s32 *)", "(u32 *)", "(u16 *)", "(u8 *)", ""])
        if k < .35:
            lines.append(f"*{cast}(({c} * {scols}) + (({r} * {hex(stride)}) + &{sym(0)})) = {rng.choice(['0', '1', 'n'])};")
        elif k < .45:
            lines.append(f"*{cast}(({c} << {1 if scols == 2 else 2}) + (({r} << 5) + &{sym(0)})) = 1;")
        elif k < .55:
            lines.append(f"*(&{sym(0)} + ({c} * {scols})) = {rng.choice(['2', 'n'])};")
        elif k < .7:
            lines.append(f"*{cast}(({c} * {scols}) + &{sym(stride)}) = {rng.choice(['3', 'x'])};")
        elif k < .8:
            lines.append(f"*{cast}(({c} * {scols}) + (&{sym(0)} + {hex(stride)})) = 1;")
        elif k < .9:
            lines.append(f"x = *(((D_80093278 / 10) * 0x15) + &{sym(0x300)} + D_800B84C0);")
        else:
            lines.append(rng.choice(["g(&" + sym(0) + ");", f"x = {sym(0)};", f"*(s32 *)({sym(0)}) = 1;"]))
    temp = ""
    body = "\n".join("    " + l for l in lines)
    if rng.random() < .35:
        body = "    var_a2 = 0;\n    var_v0 = 0 * 2;\n" + body + "\n    var_a2 += 1;\n    var_v0 = var_a2 * 2;"
        temp = "    s32 var_a2;\n    s32 var_v0;\n"
    src = "typedef int M2C_UNK;\n" + "\n".join(decl) + "\nextern s32 D_80093278;\n\nvoid f(s32 arg0, s32 arg1) {\n    s32 n;\n    s32 i;\n    s32 r;\n    s32 x;\n" + temp + "\n" + body + "\n}\n"
    header = rng.choice(["", "", "", f"extern short {sym(0)}[];", f"extern int {sym(stride)};"])
    return [src, rng.choice(["f"] * 24 + ["other"]), header]


FUNCTIONS = {"symbol_row_arrays.variants": args}
