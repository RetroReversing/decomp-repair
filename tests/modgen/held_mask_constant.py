"""Generators for held_mask_constant: m2c's `4 & 0xFFFF` operands, with and without temporaries and target asm."""


def mask(rng):
    k = rng.choice(["4", "0x10", "3U", "7", "300", "0", "70000"])
    m = rng.choice(["0xFFFF", "0xFFFF", "0xFF", "0xffff", "0XFF", "0xFFFFU"])
    return f"{k} & {m}"


def body(rng):
    lines = []
    temp = rng.random() < .6
    if temp:
        lines.append(f"    {rng.choice(['u16', 's32', 'int', 'u8'])} t;")
    for _ in range(rng.randint(1, 4)):
        kind = rng.choice(["temp", "arg", "arg", "assign", "cmp", "bad"])
        mk = mask(rng)
        if kind == "temp" and temp:
            lines.append(f"    t = {mk};")
            lines.append(rng.choice(["    if (t < abs(d)) { x = h + t; }", "    use(t);", "    t++;", "    g(t, t);"]))
        elif kind == "arg":
            lines.append(f"    spawn(a, {mk}, 2);")
        elif kind == "assign":
            lines.append(f"    x = {mk};")
        elif kind == "cmp":
            lines.append(f"    if (({mk}) < y) {{ z = 1; }}")
        else:
            lines.append(f"    x = h + {mk};")
    return "\n".join(lines)


def source(rng):
    return f"void f(int d, int h) {{\n    int x, y, z;\n{body(rng)}\n}}\n"


def args(rng):
    asm = rng.choice(["", "", "andi $a0, $s3, 0xffff", "andi $a0, $s3, 0xFF\nnop", "andi $v0, $v1, 65535", "addiu $a0, $a0, 1"])
    header = rng.choice(["", "typedef unsigned short u16;", "typedef unsigned char u8; u16 held_4;", "int held_3;"])
    return [source(rng), rng.choice(["f"] * 9 + ["z"]), header, asm]


FUNCTIONS = {"held_mask_constant.variants": args}
