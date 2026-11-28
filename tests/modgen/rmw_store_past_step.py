"""Generators for rmw_store_past_step (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    base = rng.choice(["H", "hist", "tbl"])
    ty = rng.choice(["u32", "s32", "u16", "unsigned int", "unsigned   char", "int", "f32"])
    decl = rng.choice([f"{ty} *{base};", f"{ty} {base}[4];", f"extern {ty} {base}[];", f"{ty} {base};", f"{ty}* {base};"])
    ind = rng.choice(["    ", "    ", "\t"])
    op = rng.choice(["+", "-", "&", "|", "^", "+", "+"])
    idx = rng.choice(["len", "i + 1", "q[0]", "a;b"])
    val = rng.choice(["1", "x", "x + 2", "(y)", "  z  ", "f(a)"])
    lines = [f"{ind}{base}[{idx}] {op}= {val};"]
    for _ in range(rng.randint(0, 3)):
        lines.append(ind + rng.choice(["i++;", "q++;", "--n;", "n += 4;", "p -= 0x10u;", "len++;", "x();", f"{base}++;", "k = 1;", "++len;", "i += x;"]))
    if rng.random() < .15:
        lines.insert(0, f"{ind}volatile int vv;")
    pre = [ind + decl] if rng.random() < .6 else []
    body = "\n".join(pre + lines + ([""] if rng.random() < .5 else []))
    header = rng.choice(["", "", f"extern {ty} *{base};\n", f"extern {ty} {base}[10];\n", f"extern {ty} *{base}; extern int {base}[3];\n"])
    if rng.random() < .1:
        body += "\n" + common.c_text(rng, 4)
    if rng.random() < .1:
        body += f"\n{ind}hv = 3;"
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, body), name, header]


FUNCTIONS = {"rmw_store_past_step.variants": variants}
