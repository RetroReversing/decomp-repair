"""Generators for switch_byte_mask (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    ch = rng.choice(["ch", "c", "v"])
    p = rng.choice(["p", "str", "buf"])
    body = [rng.choice(["s32 %s;", "u32 %s;", "int %s;", "unsigned int %s;", "unsigned %s;", "s16 %s;", "long %s;", "u8 %s;", "float %s;", "  short  %s ;"]) % ch]
    if rng.random() < .8:
        body.append(rng.choice([f"u8 *{p};", f"unsigned char * {p};", f"M2C_UNK8 *{p};", f"s8 *{p};"]))
    for _ in range(rng.randint(1, 3)):
        value = rng.choice([f"*{p}", f"* {p}", f"{p}[i]", f"{p}[i + 1]", f"x & 0xFF", f"(x + 1) & 0xff", f"(u8) y", f"( unsigned char ) y", "z", f"*q", "3", f"{p}[0][1]"])
        body.append(f"{ch} = {value};")
    if rng.random() < .15:
        body.append(rng.choice([f"{ch} += 1;", f"{ch}++;", f"--{ch};", f"{ch} >>= 2;", f"if ({ch} == 3) {{ }}", f"q.{ch} = 1;"]))
    for _ in range(rng.randint(1, 2)):
        var = ch if rng.random() < .9 else "other"
        body.append(f"switch ({var}{rng.choice(['', ' & 0xFF', ' & 0xff', '&0XfF', ' & 0x7F'])}) {{ case 1: break; }}")
    if rng.random() < .07:
        body.append("volatile int w;")
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n    ".join(body)), name, rng.choice(["", "", "extern u8 *p;", "u8 str[4];", "extern unsigned char buf[8];"])]


FUNCTIONS = {"switch_byte_mask.variants": variants}
