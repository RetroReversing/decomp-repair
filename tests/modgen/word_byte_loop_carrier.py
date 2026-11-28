"""Generators for word_byte_loop_carrier (tests/module_diff.py): a byte parameter copied to a u8 local that a do-while loop compares against."""

REGS = ["$s0", "$s1", "$s2", "$v1", "$t0"]


def source(rng):
    arg = rng.choice(["c", "ch", "arg1", "b"])
    local = rng.choice(["t", "tmp", "v"])
    ty = rng.choice(["u8"] * 6 + ["unsigned char", "s8"])
    ty2 = rng.choice(["u8", "unsigned  char"])
    first = rng.choice(["char *s", "u8 *s", "s32 a", "u8 *s", "u8 *s"])
    ntype = rng.choice(["u8"] * 6 + ["unsigned char", "u16"])
    pre = rng.choice(["    if (" + local + " == 0) { return; }\n", "    if (" + local + " == 0) { return; }\n", "    if (" + local + " == 0x2F) { return; }\n", "    if (" + local + " == 47) { x = 1; }\n"] * 2 + ["    if (" + local + " == 0) { return; }\n"] * 4)
    mid = rng.choice([""] * 12 + [f"    {arg} = 3;\n", f"    {arg}++;\n", f"    x = &{arg};\n", f"    {arg} == 2;\n", f"    {arg} <<= 1;\n"])
    loopvar = local if rng.random() < .92 else "z"
    extra = rng.choice(["", "", "", "", "", "    x = " + local + ";\n"])
    assign = rng.choice([f"    {local} = {arg};\n"] * 9 + [f"    {local} = {arg}; {local} = {arg};\n", f"    {local} = 1;\n"])
    cmpop = rng.choice(["=="] * 5 + ["!="])
    return (f"void foo({first}, {ntype} {arg}) {{\n    {ty} {local};\n{assign}{mid}{pre}{extra}    do {{ if (s[i] {cmpop} {loopvar}) {{ break; }} i++; }} while (i < 4);\n"
            f"    if (1) {{ y = 2; }}\n}}\n").replace("u8 " + local, ty2 + " " + local, 1 if rng.random() < .3 else 0)


def asm(rng):
    a, m, c = rng.choice(REGS), rng.choice(REGS), rng.choice(REGS)
    op = rng.choice(["move", "addu", "or"])
    suffix = rng.choice(["", ", $zero"])
    andi = rng.choice(["andi", "andi", "ANDI"]) 
    imm = rng.choice(["0xff", "255", "0xFF", "0xff", "0xff", "0xfe"])
    ca = a if rng.random() < .9 else m
    cm = m if rng.random() < .9 else c
    lines = [f"  {op} {a}, $a1{suffix}", f"  {andi} {m}, {ca}, {imm}", f"  move {c}, {cm}", f"  lbu $t9, 0($a0)", f"  beq $t9, {c}, .L1", "  nop"]
    if rng.random() < .1:
        lines[2] = "  nop"
    return "/* 1 */\n" + "\n".join(lines) + "\n"


def variants(rng):
    for _ in range(50):
        src = source(rng)
        break
    a = asm(rng) if rng.random() < .97 else ""
    return [src, "foo" if rng.random() < .97 else "bar", "mips" if rng.random() < .97 else "arm", a]


FUNCTIONS = {"word_byte_loop_carrier.variants": variants}
