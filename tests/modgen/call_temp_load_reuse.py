"""Generators for call_temp_load_reuse (tests/module_diff.py): `temp = call(); ...; x = load & K;` shapes."""
from . import common

WIDE = ["s32", "u32", "int", "unsigned int", "unsigned", "signed int", "register s32", "s16", "u8"]


def variants(rng):
    temp, x, y = rng.sample(["temp_v0", "temp_a1", "var_v1", "t", "sp1C", "v"], 3)
    lines = ["void f(void *a0) {"]
    lines.append(f"    {rng.choice(WIDE)} {temp};")
    lines.append(f"    {rng.choice(['s32', 'u32', 'int', 'register s32', 'unsigned char'])} {x};")
    if rng.random() < .5:
        lines.append(f"    s32 {y};")
    lines.append(f"    {temp} = {rng.choice(['', '(s32) ', '( u32 )'])}func_80001000(a0, 1);")
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice(["    g(a0);", "    q = 3;", "    if (q) {", "    }", "    func_80002000();", "    z = z + 1;"]))
    e = rng.choice(["a0->x", "*(u8 *)a0", "D_80001234", "a0[2]", f"{temp} + 1", "h(a0)", "p->v"])
    lines.append(f"    {x} = {e} & {rng.choice(['0xFF', '0x1F', '255', '0Xff'])};")
    if rng.random() < .3:
        lines.append(f"    {y} = {rng.choice(['a0->y', 'b[1]'])} & 0xFF;")
    if rng.random() < .3:
        lines.append(f"    r = {temp};")
    if rng.random() < .15:
        lines.append(f"    p = &{temp};")
    if rng.random() < .1:
        lines.append("    asm(\"nop\");")
    if rng.random() < .25:
        lines.append(common.c_text(rng, 4))
    lines.append("}")
    return ["\n".join(lines) + "\n", rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"call_temp_load_reuse.variants": variants}
