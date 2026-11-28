"""Generators for branch_join_address_local (tests/module_diff.py): a call after an `if` holding calls, passing a stack slot's address."""
from . import common
from .wave3_m_common import func

SLOTS = ["A0", "10", "1C", "20", "7F"]


def variants(rng):
    ind = "    "
    slot = rng.choice(SLOTS)
    arg = rng.choice([f"&sp{slot}", f"& sp{slot}", f"&sp{slot.lower()}", f"&sp{rng.choice(SLOTS)}", f"sp{slot}"])
    sep = rng.choice([", ", ",", " , "])
    call = f"draw(buf{sep}x{sep}{arg}{sep}0);"
    shape = rng.random()
    if shape < .5:
        branch = f"if (n < 20) {{\n{ind*2}sprintf(buf, \"%d\", n);\n{ind}}} else {{\n{ind*2}sprintf(buf, \"none\");\n{ind}}}"
    elif shape < .65:
        branch = f"if (n < 20) {{\n{ind*2}foo();\n{ind}}} else if (n > 30) {{\n{ind*2}bar(1);\n{ind}}} else {{\n{ind*2}baz();\n{ind}}}"
    elif shape < .8:
        branch = f"if (n < 20) {{\n{ind*2}x = 1;\n{ind}}}"
    elif shape < .9:
        branch = f"if (f(n)) {{\n{ind*2}x = 1;\n{ind}}}"
    else:
        branch = f"while (n) {{\n{ind*2}foo();\n{ind}}}"
    lines = [ind + branch, ind + call]
    if rng.random() < .3:
        lines.append(ind + f"y = g(&sp{rng.choice(SLOTS)}, 1);")
    if rng.random() < .1:
        lines.insert(0, ind + "__repair_held_address = 0;")
    if rng.random() < .1:
        lines.append(common.c_text(rng, 3))
    held = rng.choice(["$s0", "$s1", "$fp", "$t0"])
    asm = f"addiu {held}, $sp, 0x{slot if rng.random() < .85 else rng.choice(SLOTS)}\njal draw\n"
    r = rng.random()
    if r < .05:
        asm = ""
    elif r < .1:
        asm = f"addiu $s0, $sp, {int(rng.choice(SLOTS), 16)}\n"
    name = "func_80001234" if rng.random() < .96 else "missing"
    return [func(rng, "\n".join(lines)), name, asm]


FUNCTIONS = {"branch_join_address_local.variants": variants}
