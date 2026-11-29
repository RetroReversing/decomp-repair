"""Generators for masked_reuse_repairs: MIPS functions with 32-bit locals, cast/mask temporaries and dead destinations."""

TYPES = ["s32", "s32", "u32", "int", "unsigned int", "s16", "u8", "signed int"]


def function(rng):
    names = rng.sample(["a", "b", "c", "d", "val_1", "val_2", "tmp", "len_0", "len_1"], rng.randint(3, 6))
    v = lambda: rng.choice(names)
    decl = "".join(f"    {rng.choice(TYPES)} {n};\n" for n in names)
    if rng.random() < .3:
        decl += "    u16 h;\n"
    lines = []
    for n in names:
        if rng.random() < .8:
            lines.append(f"    {n} = {rng.choice(['foo(1)', 'g_x', '3', 'bar(' + v() + ')'])};")
    for _ in range(rng.randint(1, 4)):
        src, dst = v(), v()
        form = rng.choice(["(u16) {s}", "(u8){s}", "(unsigned short) {s}", "(unsigned char) {s}", "{s} & 0xFFFF", "{s} & 0xFF", "{s} & 65535",
                           "{s} & 255u", "{s} & 0xff", "{s} & 0xFFF", "(u16) {s} + 1", "(u16) {s}[2]", "{s} & 0xFF00"])
        r = rng.random()
        if r < .45:
            lines.append(f"    {dst} = {form.format(s=src)};")
        elif r < .65:
            lines.append(f"    call({form.format(s=src)}, {v()});")
        elif r < .75:
            lines.append(f"    call({v()}, {form.format(s=src)});")
        elif r < .8:
            lines.append(f"    if ({form.format(s=src)}) {{\n        {dst} = {v()};\n    }}")
        elif r < .85:
            lines.append(f"    return {form.format(s=src)};")
        elif r < .9:
            lines.append(f"    {dst} = {v()} + ({form.format(s=src)});")
        else:
            lines.append(f"    while ({v()}) {{\n        {dst} = {form.format(s=src)};\n    }}")
        if rng.random() < .3:
            lines.append(f"    use({v()});")
    body = "\n".join(lines) + "\n"
    src = f"void func(s32 arg) {{\n{decl}{body}}}\n"
    r = rng.random()
    if r < .04:
        src = src.replace("{\n", "{\n    volatile s32 vv;\n", 1)
    elif r < .07:
        src = src.replace("call(", "call(&", 1)
    elif r < .09:
        src = src.replace("{\n", "{\n    asm(\"nop\");\n", 1)
    return src


def args_(rng):
    return [function(rng), rng.choice(["func"] * 20 + ["nope"])]


FUNCTIONS = {"masked_reuse_repairs.variants": args_}
