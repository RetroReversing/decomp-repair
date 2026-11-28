"""Generators for global_read_local (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    glob = rng.choice(["gIndex", "gWidth", "gSum"])
    other = "gSum" if glob != "gSum" else "gWidth"
    header = "typedef unsigned char u8;\ntypedef int s32;\n"
    for g, t in (("gIndex", "s32"), ("gWidth", "u16"), ("gSum", "unsigned  int")):
        if rng.random() < .9:
            header += f"extern {t} {g};\n"
    stores = ["*pa = buf[y + r];", "*pa += buf[y + 1];", "p->x = 3;", "q[2] = r;", "(*(s16 *)((char *)(p) + 2)) = 0;", "((Rec *) p)->x |= 4;"]
    reads = [f"*pa += buf[{glob} + r];", f"*pa += buf[{glob} + 2];", f"r = {glob};", f"x = {glob} * 2;", f"{glob} = 3;", f"pb = &{glob};", f"{glob} += 1;", f"h({glob});", f"y = {other} + {glob};"]
    body = []
    for _ in range(rng.randint(2, 9)):
        r = rng.random()
        if r < .35:
            body.append(rng.choice(stores))
        elif r < .8:
            body.append(rng.choice(reads[:4] + reads[:4] + reads[4:]))
        else:
            body.append(rng.choice(["x = 1;", "if (c) {", "}", "while (r) {", ""]))
    ind = rng.choice(["    ", "\t", "  "])
    code = "\n".join(ind + b for b in body)
    if rng.random() < .1:
        code = common.c_text(rng, 2) + code
    pre = "    s32 *pa;\n" if rng.random() < .5 else ""
    src = func(rng, pre + code)
    hdr_in_src = rng.random() < .5
    if hdr_in_src:
        return [header + src, "func_80001234" if rng.random() < .95 else "x", ""]
    return [src, "func_80001234", header]


FUNCTIONS = {"global_read_local.variants": variants}
