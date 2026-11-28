"""Generators for masked_constant_live_source (tests/module_diff.py): m2c goto-form C with `var_v0 = 0 & 0xFF;` and the assembly."""
from . import common

VARS = ["var_v0", "var_v1", "var_a0", "temp_v0", "flag", "x"]
KS = ["0", "0", "1", "0x0", "0x10", "010", "0U", "5"]
MASKS = ["0xFF", "0xFF", "0xFFFF", "0xff", "0XFF", "0xFFF"]


def variants(rng):
    lines = ["void f(char *a0) {"]
    vs = rng.sample(VARS, 4)
    for v in vs:
        lines.append(f"    s32 {v};")
    k = rng.choice(KS)
    for _ in range(rng.randint(1, 3)):
        lines.append(f"    {rng.choice(vs)} = {rng.choice([k, k, rng.choice(KS)])};")
    m = rng.choice(MASKS)
    lines.append(f"    {rng.choice(vs)} = {rng.choice([k, k, '3'])} & {m};")
    if rng.random() < .7:
        lines.append(f"    {rng.choice(vs)} = {rng.choice(vs)} & {m};")
    if rng.random() < .3:
        lines.append(f"    {rng.choice(vs)} = {k} & {rng.choice(MASKS)};")
    if rng.random() < .15:
        lines.append(rng.choice(["    asm(\"nop\");", "    volatile int q;", "#if 1"]))
    if rng.random() < .3:
        lines.append(common.c_text(rng, 4))
    lines.append("}")
    asm = rng.choice(["", "", "andi $v0, $v1, 0xff\n", "andi $v0, $v1, 0xffff", "ANDI $a0,$v0,0xFF", "move $v0, $zero"])
    return ["\n".join(lines) + "\n", rng.choice(["f"] * 9 + ["g"]), asm]


FUNCTIONS = {"masked_constant_live_source.variants": variants}
