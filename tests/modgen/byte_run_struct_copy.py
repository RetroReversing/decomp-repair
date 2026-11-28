"""Generators for byte_run_struct_copy: m2c's byte-at-a-time loads into sp locals, with spoilers (gaps, other bases, escapes, 0-prefixed numbers)."""


def read(rng, base, off, temp):
    form = rng.random()
    if form < .3:
        return f"*(s8 *) ((char *) (&{base}) + {off})"
    if form < .5:
        return f"*(u8 *) (({'(char *) ' if rng.random() < .5 else ''}{temp}) + {off - 0x40 if off >= 0x40 else off})"
    if form < .65:
        return f"M2C_FIELD(&{base}, s8 *, {off})"
    if form < .75:
        return f"*(s8 *) (&{base} + {off})"
    if form < .8:
        return f"*(s8 *) ((char *) ({base}) + 0{off})"
    return f"*(s8 *) ((char *) {rng.choice([base, '&' + base, '(' + base + ')'])} + {rng.choice([hex(off), str(off)])})"


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    base = rng.choice(["sym", "D_80001000", "tbl"])
    first = rng.choice([0x20, 0x1C, 0x2A])
    n = rng.randint(1, 5)
    typ = rng.choice(["s8", "s8", "u8", "char", "s16"])
    decls = [f"    {typ} sp{first + k:X};" for k in range(n)]
    if rng.random() < .3:
        decls.append("    char *temp;")
    use_temp = rng.random() < .5
    lines = []
    if use_temp:
        lines.append(f"    temp = &{base} + 0x40;")
    for k in range(n):
        lines.append(f"    sp{first + k:X} = {read(rng, base, 0x40 + k, 'temp')};")
        if rng.random() < .15:
            lines.append(f"    q = {rng.choice(['3', 'r + 1'])};")
        if rng.random() < .05:
            lines.append("    foo();")
    lines.append(f"    f(&sp{first:X});")
    if rng.random() < .4:
        lines.append(f"    g(sp{first + 1:X}, &sp{first + 1:X}, temp);")
    if rng.random() < .1:
        lines.append(f"    sp{first:X} = 2;")
    if rng.random() < .15:
        lines.append(f"    h(&sp{first + 2:X});")
    if rng.random() < .1:
        lines = [x for x in lines if "f(&" not in x]
    src = f"void {name}(void) {{\n" + "\n".join(decls) + "\n" + "\n".join(lines) + "\n}\n"
    return [src, name if rng.random() < .95 else "h"]


FUNCTIONS = {"byte_run_struct_copy.variants": args}
