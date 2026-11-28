"""Generators for measured_kmc_packed_bits (tests/module_diff.py): the packed-bit expression with its 31 rows of evidence."""
TARGET = """andi $v0, $s0, 31
beqz $v0, 96
sll $a0, $v0, 12
lw $s1, 24($s2)
sll $v0, $v0, 1
lui $v1, 256
or $v0, $v0, $v1
or $a0, $a0, $v0
sw $a0, ($s1)""".splitlines()


def rows(rng):
    out = [[" ", line, line] for line in TARGET]
    if rng.random() < .1:
        out[2][1] = "sll $a0, $v0, 0xc"
    out += [[" ", "nop", "nop"] for _ in range(20)]
    out += [["<", "sll $v0, $v0, 1", ""], [">", "", "sll $v1, $a0, 1"]]
    if rng.random() < .15:
        out[-1][2] = "sll $v1, $a0, 2"
    if rng.random() < .1:
        out.pop()
    if rng.random() < .05:
        out[-3][0] = "<"
        out[-3][1] = "ori $v0, $v0, 0x1f"
    return out


def variants(rng):
    value = rng.choice(["value", "x"])
    mask = rng.choice(["0x1F"] * 4 + ["31", "0x01f", "0xFFFF"])
    shift = rng.choice(["0xC", "12", "0x0C"] * 3 + ["0xD"])
    mult = rng.choice(["* 2"] * 4 + ["*2", "* 3"])
    lit = rng.choice(["0x01000000"] * 3 + ["0x1000000", "0x2000000"])
    decl = rng.choice([f"    s32 {value};"] * 8 + [f"    u32 {value};", f"    volatile s32 {value};"])
    extra = rng.choice([""] * 8 + [f"    {value}++;", f"    escape(&{value});", f"    {value} = 3;"])
    src = (f"void f(void *arg) {{\n{decl}\n    u16 word;\n    word = M2C_FIELD(arg, u16 *, 0x7A);\n    {value} = word & {mask};\n{extra}\n"
           f"    if ({value} != 0) {{\n        M2C_FIELD(d, s32 *, 0) = (s32) (({value} << {shift}) | (({value} {mult}) | {lit}));\n    }}\n}}\n")
    return [src, rng.choice(["f"] * 9 + ["zz"]), "", rows(rng)]


FUNCTIONS = {"measured_kmc_packed_bits.variants": variants}
