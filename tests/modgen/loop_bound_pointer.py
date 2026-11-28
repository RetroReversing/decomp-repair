"""Generators for loop_bound_pointer (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    g = rng.choice(["gCount", "gVisibleSaveSlotCount", "i2", "n"])
    ty = rng.choice(["s32", "u8", "unsigned int", "signed short", "int", "long", "float", "s16", "unsigned  char"])
    vol = rng.choice(["", "", "", "volatile "])
    pre = f"extern {vol}{ty} {g};\n" if rng.random() < .9 else ""
    if rng.random() < .3:
        pre = f"  {pre}"
    ops = rng.choice(["<", "<", "<="])
    reads = rng.choice([f"x = {g};", f"switch ({g}) {{ case 1: break; }}", f"y += {g} * 2;", f"z = f({g});", "x = 1;", f"{g} = 3;", f"{g}++;", f"p = &{g};", f"{g} += 1;", f"{g} == 2;", f"s.{g} = 1;"])
    loop = f"for ({rng.choice(['i = 0', 'i=0', ''])}; i {ops} {g}{rng.choice(['', ' '])}; {rng.choice(['i++', 'i += 1'])}) {{\n        {reads}\n        {rng.choice(['', 'w = ' + g + ';'])}\n    }}"
    if rng.random() < .15:
        loop = rng.choice(["for (i = 0; i < 4; i++) { q = 1; }\n    ", "for (i = 0; i < f(x); i++) { q = 1; }\n    ", f"for (i = 0; {g} < i; i++) {{ q = 1; }}\n    "]) + loop
    if rng.random() < .05:
        loop += f"\n    loop_bound_ptr = 0;"
    body = loop
    if rng.random() < .1:
        body = common.c_text(rng, 4) + "\n" + body
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, body, pre=pre), name]


FUNCTIONS = {"loop_bound_pointer.variants": variants}
