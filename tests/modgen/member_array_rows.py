"""Generators for member_array_rows (tests/module_diff.py): M2C_FIELD and `*(T *)(...)` accesses of `BASE + (i * stride) + K` (scaled terms
in any order and spelling, casts, parentheses) over one or several bases/indexes/strides, with kinds of every width, accesses that do not fit a row,
and the spellings that make the repair refuse or Python raise (octal-looking literals)."""
NAME = "func_80001234"


def address(rng, base, index, stride, const):
    scaled = rng.choice([f"({index} * {stride})", f"({stride} * {index})", f"({index} * {stride})", f"{index} * {stride}",
                         f"({index} << {stride.bit_length() - 1})" if stride & (stride - 1) == 0 else f"({index} * {stride})"])
    parts = [f"{base}", scaled] + ([str(const)] if const else [])
    if rng.random() < .3:
        parts.reverse()
    out = " + ".join(parts)
    if rng.random() < .15:
        out = f"(u8 *) {base} + {scaled}" + (f" + {const}" if const else "")
    if rng.random() < .05:
        out = out.replace("+", "-", 1)
    return out


def access(rng, base, index, stride):
    kind = rng.choice(["u8", "s8", "u16", "s16", "s32", "u32", "f32", "char", "short", "int", "unsigned char", "signed int", "unsigned short",
                       "float", "unsignedchar"] if rng.random() < .3 else ["u8", "s16", "s32", "u16"])
    width = {"u8": 1, "s8": 1, "char": 1, "unsigned char": 1, "unsignedchar": 1, "u16": 2, "s16": 2, "short": 2, "unsigned short": 2}.get(kind, 4)
    const = rng.choice([0, width, 2 * width, 3 * width, 3 * width + 1, stride + width, 0x30 + width * 2, width * 7]) if rng.random() < .9 else rng.choice([0, 1, 3, 5])
    expr = address(rng, base, index, stride, const)
    if rng.random() < .5:
        extra = rng.choice([0, width, 1])
        form = f"M2C_FIELD(({address(rng, base, index, stride, const)}), {kind} *, {extra})"
        if rng.random() < .03:
            form = form.replace(f", {extra})", ", 010)")
    else:
        form = f"*({kind} *)({expr})"
    return form


def variants(rng):
    bases = rng.sample(["D_80001000", "D_8000A000", "gTable", "base"], rng.randint(1, 2))
    indexes = rng.sample(["i", "j", "k"], rng.randint(1, 2))
    strides = [rng.choice([16, 16, 12, 0x20, 8, 24, 4, 1])] + [rng.choice([16, 0x20])]
    lines = []
    for n in range(rng.randint(1, 7)):
        a = access(rng, rng.choice(bases), rng.choice(indexes), rng.choice(strides))
        lines.append(rng.choice([f"    x = {a};\n", f"    {a} = x;\n", f"    {a} = {n};\n", f"    g({a});\n", f"    {a} += 1;\n"]))
    pre = rng.choice([""] * 6 + ["    /* rows */\n", "#define X 1\n"])
    src = f"void {NAME}(s32 i, s32 j, s32 k) {{\n    s32 x;\n{pre}" + "".join(lines) + "}\n"
    if rng.random() < .1:
        src = "struct __rows_D_80001000_10 { char a; };\n" + src
    return [src, NAME if rng.random() < .96 else "zz"]


FUNCTIONS = {"member_array_rows.variants": variants}
