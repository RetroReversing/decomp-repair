"""Generators for integer_address_store_drafts (tests/module_diff.py): m2c's untyped integer-address stores, varied."""
NAMES = ["f", "func_80001000"]


def stmt(rng):
    return rng.choice([
        "*((*count * 0xA10) + base) = 0;",
        "*(p + (i * 4)) = x;",
        "*((s32 *)(p + 4)) = 1;",
        "*(p) = 3;",
        "*(q + 8) = y;",
        "*(u8 *)(p + i * 2) = 0;",
        "*(a + b) == 1;",
        "*(base + (n & 0xFF)) = *(src + 1) + 2;",
        "x = 1;",
        "*(s16 *)(base + k) = 0;",
    ])


def store_line(rng):
    op = rng.choice(["sb", "sh", "sw", "sw", "sh", "lw"])
    reg = rng.choice(["$v0", "$v1", "$sp", "$a0", "$s1"])
    off = rng.choice(["0", "4", "-0x10", "0x1C", "12"])
    return f"{rng.choice(['', 'glabel ', '/* 1 */ '])}{op} $zero, {off}({reg})"


def variants(rng):
    name = rng.choice(NAMES)
    ind = rng.choice(["  ", "    ", "\t"])
    body = "".join(ind + stmt(rng) + "\n" for _ in range(rng.randint(0, 4)))
    source = f"void {name}(void)\n{{\n{ind}int x;\n{body}}}\n"
    if rng.random() < .05:
        source = source.replace("{", "{\n#if 1\n", 1)
    asm = "\n".join(store_line(rng) for _ in range(rng.randint(0, 9)))
    return [source, name if rng.random() < .97 else "zz", asm]


FUNCTIONS = {"integer_address_store_drafts.variants": variants}
