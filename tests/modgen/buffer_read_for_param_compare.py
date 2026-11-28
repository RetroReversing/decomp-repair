"""Generators for buffer_read_for_param_compare (tests/module_diff.py): a function that fills a `spNN` buffer and compares a parameter, with target assembly loading from the buffer."""

LOADS = ["lh", "lhu", "lb", "lbu", "lw", "lh", "lh"]


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    base = rng.choice([0x10, 0x18, 0x20, 0xA, 0x1C])
    ty = rng.choice(["char", "char", "u8", "s16", "s32", "unsigned char", "int", "char", "u8"])
    size = rng.choice(["0x28", "0x10", "40", "8", "0x08", "0x28", "0x40", "0", "0X20"])
    buf = rng.choice([f"sp{base:X}", f"sp{base:x}", f"sp{base:X}", f"sp{base:X}", f"sp{base:X}", "buf"])
    cast = rng.choice(["", "", "(unsigned char) ", "(s16) ", "(signed  char)", "(int) "])
    p = rng.choice(["arg0", "arg1", "x"])
    op = rng.choice(["==", "!=", "<", ">=", "<="])
    k = rng.choice(["1", "0x2", "3u", "0", "07"])
    extra = rng.choice(["", "", f"    {buf}[0] = 1;\n", f"    use(*({ty} *)({buf} + 0x4));\n"])
    body = f"    {ty} {buf}[{size}];\n    call({p} + 0x10, {buf});\n{extra}    if ({cast}{p} {op} {k}) {{\n        g();\n    }}\n"
    if rng.random() < .1:
        body += "    volatile int z;\n"
    src = f"void {name}(s32 arg0, s32 arg1, int x) {{\n{body}}}\n"
    lines = []
    if rng.random() < .85:
        lines.append(f"/* 1 */ addiu $a1, $sp, {rng.choice([hex(base), hex(base), str(base), '0x' + format(base, 'x')])}")
    for _ in range(rng.randint(0, 3)):
        off = base + rng.choice([0, 2, 4, 0x26, 0x27, 6, 8, 2, 4, 6, 8, 1])
        o = rng.choice([hex(off), hex(off), str(off), "010"] if rng.random() < .2 else [hex(off), str(off)])
        lines.append(f"/* 2 */ {rng.choice(LOADS)} $v1, {o}($sp)")
    asm = "\n".join(lines) if rng.random() < .97 else ""
    return [src, name if rng.random() < .95 else "g", asm]


FUNCTIONS = {"buffer_read_for_param_compare.variants": args}
