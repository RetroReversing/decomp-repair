"""Generators for narrow_shift_mask (tests/module_diff.py): narrow locals shifted, masked or not."""
from . import common
from .wave3_m_common import func


def variants(rng):
    ty = rng.choice(["u8", "u16", "unsigned char", "unsigned  short", "u32", "s16"])
    names = ["ent", "v", "b"]
    decl = f"{ty} {', '.join(rng.sample(names, 2))}" + rng.choice(["", " = 3", ", q = 1"]) + ";"
    lines = [decl]
    for _ in range(rng.randint(1, 4)):
        v = rng.choice(names)
        k = rng.choice(["1", "4", "7", "8", "12", "0", "15", "16", "07"])
        sh = f"({v}{rng.choice([' ', ''])}>>{rng.choice([' ', ''])}{k})"
        mask = rng.choice(["", "", "", " & 0x1FF", " & 0xFF", " & 7", "&511", " & 0x0F", " & 6", " & 010", " & 0x7"])
        lines.append(rng.choice([f"x = {sh}{mask};", f"f({sh}{mask});", f"x = a + {sh}{mask};", f"y = a[{sh}{mask}];", f"z = ({sh}{mask}) * 2;", f"g(a, {sh}{mask}, b);"]))
    body = "    " + "\n    ".join(lines)
    if rng.random() < .1:
        body += "\n    " + common.c_text(rng, 4)
    return [func(rng, body), "func_80001234" if rng.random() < .95 else "missing"]


FUNCTIONS = {"narrow_shift_mask.variants": variants}
