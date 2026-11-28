"""Generators for symbol_base_unwrap (tests/module_diff.py): `void **P; P = &gActor; *P = NULL;` scaffolding."""
from . import common


def variants(rng):
    p, sym = rng.choice(["__base_gActor", "p", "base"]), rng.choice(["gActor", "D_80001000", "g"])
    if rng.random() < .05:
        sym = p
    decl = rng.choice([f"    void **{p};", f"    const void * {p};", f"    s32 *{p};", f"    s32 * const {p};", f"    volatile s32 **{p};", f"    s32 {p};", ""])
    wrap = rng.choice([("", ""), ("", ""), ("do { ", " } while (0);"), ("{ ", " }"), ("{\n        ", "\n    }"), ("do {\n", "\n    } while (0);"), ("{ do { ", " } while (0); }"),
                       ("if (c) { ", " }")])
    setting = f"    {wrap[0]}{p} = &{sym};{wrap[1]}"
    uses = []
    for _ in range(rng.randint(0, 5)):
        uses.append("    " + rng.choice([
            f"*{p} = NULL;", f"if ((*{p}) != NULL) {{", f"f(*{p});", f"x = a * {p};", f"x = a * *{p};", f"{p}[1] = 0;", f"{p}->f = 1;", f"g({p});",
            f"{p}++;", f"y = (*{p}) == 0;", f"z = ( * {p} );", f"h((*{p}), (*{p}));", f"w = (*{p});", f"x = a - *{p};", f"u = x.{p};", "}",
            f"y = *\t{p} + 1;", f"y = (*{p});"]))
    lines = [decl, setting] + uses if rng.random() < .9 else [setting, decl] + uses
    if rng.random() < .15:
        lines.append(f"    {p} = &other;")
    if rng.random() < .2:
        lines.append("    /* " + p + " */")
    src = "void func_80001000(void) {\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .2:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["func_80001000"] * 9 + ["missing"])]


FUNCTIONS = {"symbol_base_unwrap.variants": variants}
