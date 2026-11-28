"""Generators for float_negation_cast_order: -(f32) x / K <-> -x / K and (f32)-x."""
from . import common

NAMES = ["func_80001234", "particle_quad", "calc"]


def source(rng, name):
    has_f32 = rng.random() < 0.55
    comment_f32 = rng.random() < 0.15
    pre = "typedef float f32;\n" if has_f32 else ("/* f32 */\n" if comment_f32 else "")
    other = "void other(void) { f32 z; }\n" if (not has_f32 and rng.random() < 0.2) else ""
    lines = [f"{pre}{other}f32 {name}(Particle *p, s32 *a, s32 i) {{"]
    n_sites = rng.randint(1, 10)
    for k in range(n_sites):
        expr = rng.choice([
            "p->y",
            "p->/*c*/y",
            "a[i]",
            "a[/*c*/0][1]",
            "p->pos.x",
            "x",
        ])
        op = rng.choice(["/", "*"])
        flt = rng.choice(["1.8f", "2.0", "3.0F", "1.e-2f", "0.5"])
        kind = rng.random()
        prefix = rng.choice(["r = ", "r =  ", "foo(", "c ? ", "return ", "return"])
        suffix = " : 0.0f;" if prefix == "c ? " else (");" if prefix == "foo(" else ";")
        cast = rng.choice(["f32", "float"])
        if kind < 0.4:
            lines.append(f"    {prefix}-{expr} {op} {flt}{suffix}")
        elif kind < 0.65:
            lines.append(f"    {prefix}-({cast}) {expr} {op} {flt}{suffix}")
        elif kind < 0.85:
            lines.append(f"    {prefix}({cast}) - {expr} {op} {flt}{suffix}")
        elif kind < 0.93:
            lines.append(f"    r = p->x - {expr} / {flt};")
        else:
            lines.append(f"    xreturn -{expr} / {flt};")
    if rng.random() < 0.05:
        lines.append("    ns::bad();")
    if rng.random() < 0.2:
        lines.append("    " + common.c_text(rng, 4).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "missing"
    return [source(rng, fn), name]


FUNCTIONS = {"float_negation_cast_order.variants": args}
