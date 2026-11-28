"""Generators for global_pointer_site_local (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    syms = rng.sample(["gRec", "D_80123400", "g_cur", "sPtr"], rng.randint(1, 2))
    header = []
    for s in syms:
        if rng.random() < .9:
            t = rng.choice(["Rec *", "struct Foo *", "const u8 *", "volatile s32 **", "unsigned char  *", "Rec*", "Rec * *"])
            header.append(f"extern {t}{rng.choice([' ', ''])}{s};")
    lines = []
    for _ in range(rng.randint(2, 8)):
        s = rng.choice(syms)
        lines.append("    " + rng.choice([
            f"{s}->c0 = 2;", f"{s}->d8 = {s}->x9c;", f"foo({s});", f"x = {s}->a + {s}->b;", f"{s} = 0;", f"{s} += 1;",
            f"if ({s}) {{", f"return {s};", f"y = &{s};", f"z.{s} = 1;", f"bar(1);", f"    /* {s} */ q = 1;", f"{s}->k == 1;",
            "}", "{", f"u32 {s}x;", f"u8 *p = {s};", f"baz({s}, {s});", f"b = a & {s};", "", "break;"]))
    if rng.random() < .1:
        lines.insert(rng.randint(0, len(lines)), "    pg = 1;")
    if rng.random() < .1:
        lines.append(common.c_text(rng, 2))
    src = func(rng, "\n".join(lines))
    hdr = "\n".join(header)
    if rng.random() < .3:
        src = hdr + "\n" + src
        hdr = ""
    return [src, "func_80001234" if rng.random() < .96 else "x", hdr]


FUNCTIONS = {"global_pointer_site_local.variants": variants}
