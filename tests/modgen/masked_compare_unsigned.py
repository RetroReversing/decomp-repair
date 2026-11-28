"""Generators for masked_compare_unsigned (tests/module_diff.py): `(X & K) < Y` comparisons of masked narrow values."""


def variants(rng):
    masks = ["0xFF", "0xff", "255", "0xFFFF", "0x1FFFF", "0", "0x0", "65535", "010", "0X7f", "1"]
    left = lambda: f"({rng.choice(['arg0', 'a.b', 'x[1]', 'p->q', 'v'])} & {rng.choice(masks[:8] * 3 + masks)})"
    narrow = lambda: rng.choice(["*(u8 *)(table + off)", "*((u16 *)(p + 2))", "*((u8 *)q)", "*((unsigned char *)r)", "(u8)", "(u16)",
                                 "*(unsigned short *)(z)"])
    ops = ["<", "<=", ">", ">=", "==", "<<", "->"]
    lines = []
    for _ in range(rng.randint(1, 4)):
        op = rng.choice(ops[:4] * 4 + ops[4:])
        kind = rng.choice(["mm", "mn", "mn", "nm", "nm", "mm"])
        if kind == "mm":
            c = f"{left()} {op} {left()}"
        elif kind == "mn":
            c = f"{left()} {op} {narrow()}"
        else:
            c = f"{narrow()} {op} {left()}"
        if rng.random() < .1:
            c = f"(u32) {c}"
        lines.append(rng.choice([f"    if ({c}) return -1;", f"    if ({c}) {{ x = 1; }}", f"    r = {c};", f"    while ({c}) y++;"]))
    src = "int pick(int arg0)\n{\n" + "\n".join(lines) + "\n    return 0;\n}\n"
    if rng.random() < .1:
        src = src.replace("pick", "other")
    return [src, "pick", "" if rng.random() < .9 else "#define X 1"]


FUNCTIONS = {"masked_compare_unsigned.variants": variants}
