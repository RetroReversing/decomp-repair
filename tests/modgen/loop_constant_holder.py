"""Generators for loop_constant_holder (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    n = rng.randint(2, 4)
    ptrs = "".join(f"    {rng.choice(['u8 *', 'struct Foo *', 'const s32 *', 'int*'])}p{k} = {rng.choice(['D_8000', 'gTable', 'sym'])}{k};\n" for k in range(n))
    if rng.random() < .1:
        ptrs = ptrs.replace("\n", "\n\n", 1) if rng.random() < .5 else ptrs.replace(";\n", " ;\n", 1)
    lit = rng.choice(["3", "3", "0x4", "2", "1", "0", "010", "00", "7"])
    cmps = [f"if (i {rng.choice(['==', '!='])} {lit}) {{ x++; }}" for _ in range(rng.choice([1, 2, 2, 3]))]
    if rng.random() < .15:
        cmps.append("if (j == 5) { y = 1; } if (j == 5) { y = 2; }")
    loop = rng.choice(["for (i = 0; i < 9; i++) {", "while (c) {", "do {", "z = 1;"]) + " " + " ".join(cmps) + " }"
    held = rng.choice(["i", "k", "cnt"])
    head = f"    s32 i;\n    {rng.choice(['s32', 'u32', 'unsigned int', 'u8', 'f32'])} k;\n    int cnt;\n"
    pre = rng.choice([f"    for ({held} = 0; {held} < 4; {held}++) {{ a(); }}\n", f"    {held} = 2;\n", ""])
    blk = "    {\n" + ptrs + "    " + loop + "\n    }\n"
    post = rng.choice(["", f"    {held} = 0;\n", f"    return {held};\n", f"    {held} == 1;\n", "    done();\n"])
    body = head + pre + blk + post
    if rng.random() < .1:
        body += common.c_text(rng, 3)
    name = "func_80001234" if rng.random() < .96 else "missing"
    return [func(rng, body), name]


FUNCTIONS = {"loop_constant_holder.variants": variants}
