"""Generators for duplicate_return_node_repairs (tests/module_diff.py): m2c's `goto block_5;` with a duplicate return node."""
from . import common
from .wave3_m_common import func


def variants(rng):
    ind = rng.choice(["    ", "  ", "\t"])
    val = rng.choice(["-1", "0", "1", "temp_v0", "NULL", "-1"])
    val2 = val if rng.random() < .85 else rng.choice(["-1 ", "0", "x"])
    label = rng.choice(["block_5", "block_12", "end"])
    cond_a = rng.choice(["a == 1", "(arg0 != 0)", "x < y", "f(1)", "p && q"])
    cond_b = rng.choice(["b == 2", "arg1 >= 3", "!(c)", "(d)", "a == b && c"])
    kw_else = rng.random() < .1
    stmt = rng.choice(["foo();", "x = 1;\n" + ind * 3 + "y = 2;", "return_value = 3;"])
    comment = rng.choice(["", "/* Duplicate return node #6. Try simplifying control flow for better match */\n" + ind * 2])
    goto = f"goto {label};" if rng.random() < .95 else "goto other;"
    if rng.random() < .1:
        goto += f" goto {label};"
    lines = [f"{ind}if ({cond_a}) {{",
             f"{ind*2}if ({cond_b}) {{",
             f"{ind*3}{stmt}",
             f"{ind*3}{goto}",
             f"{ind*2}}}" + (" else { y = 1; }" if kw_else else ""),
             f"{ind*2}{comment}return {val};",
             f"{ind}}}",
             f"{label}:" if rng.random() < .95 else f"{ind}{label}:",
             f"{ind}return {val2};"]
    if rng.random() < .15:
        lines.insert(3, f"{ind*3}z = 4;")
    if rng.random() < .1:
        lines.append(common.c_text(rng, 3))
    name = "func_80001234" if rng.random() < .96 else "missing"
    return [func(rng, "\n".join(lines)), name]


FUNCTIONS = {"duplicate_return_node_repairs.variants": variants}
