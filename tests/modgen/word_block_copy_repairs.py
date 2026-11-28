"""Generators for word_block_copy_repairs (tests/module_diff.py): m2c's word-by-word record copy."""
from . import common
from .wave3_m_common import func


def variants(rng):
    ind = rng.choice(["    ", "    ", "\t", "  "])
    dst = rng.choice(["temp_a0", "arg0", "dst"])
    src = rng.choice(["arg1", "src", "p"])
    d0 = rng.choice([0, 4, 0xC, 0x10])
    s0 = rng.choice([0, 0, 4, 8])
    n = rng.randint(1, 6)
    hoist_at = rng.choice([None, None, 2, 0, 1]) if n > 2 else None
    lines = []
    if hoist_at is not None:
        lines.append(f"{ind}temp_a1 = M2C_FIELD({src}, s32 *, {hex(s0 + 4 * hoist_at)});")
    for k in range(n):
        dk = d0 + 4 * k
        sk = s0 + 4 * k
        if rng.random() < .06:
            sk += 4
        if rng.random() < .05:
            dk += 8
        dd = dst if rng.random() > .05 else "other"
        dh = hex(dk) if rng.random() < .7 else str(dk)
        if hoist_at == k:
            rhs = "temp_a1"
        else:
            rhs = f"M2C_FIELD({src}, s32 *, {hex(sk)})"
        cast = rng.choice(["(s32) ", "", "(s32)"])
        lines.append(f"{ind}M2C_FIELD({dd}, s32 *, {dh}) = {cast}{rhs};")
    if rng.random() < .3:
        lines.append(f"{ind}f({dst}, temp_a1);")
    if rng.random() < .15:
        lines.insert(rng.randint(0, len(lines)), rng.choice([f"{ind}x();", "", "  y = 1;"]))
    if rng.random() < .02:
        lines.append(f"{ind}M2C_FIELD(a, s32 *, 010) = M2C_FIELD(b, s32 *, 010);")
    pre = ""
    if rng.random() < .1:
        pre = f"typedef struct {{ s32 w[{n}]; }} __repair_words{n};\n"
    body = "\n".join(lines)
    if rng.random() < .05:
        body += "\n" + common.c_text(rng, 4)
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, body, pre=pre), name]


FUNCTIONS = {"word_block_copy_repairs.variants": variants}
