"""Generators for unsigned_float_arg_unify (tests/module_diff.py): unsigned locals read through (f32)(f64)(s32) casts, with identical-arm guards near calls."""
from .wave5_l_common import wrap

NAME = "func_80001234"


def variants(rng):
    v = rng.choice(["y", "var_s0", "count"])
    w = rng.choice(["z", "var_s1"])
    ty = rng.choice(["u32", "unsigned int", "unsigned long", "unsigned", "s32", "u32"])
    cast = lambda x: rng.choice([f"(f32)(f64)(s32){x}", f"(f32)(f64){x}", f"(f32)(double){x}", f"(f32)(f64)(int){x}", f"(float) ( f64 ) ( signed int ) {x}",
                                 f"(f32){x}", f"(f32)(f64)(s32){x}[0]", f"(f32)(f64)(s32){x}->a", f"(f32)(f64)(s32){x}"])
    lines = [f"    {ty} {v};", f"    {rng.choice(['u32', 's32'])} {w};", f"    {v} = 0;"]
    for _ in range(rng.randint(1, 4)):
        lines.append(rng.choice([f"    f({cast(v)});", f"    g({cast(v)}, {cast(w)});", f"    h(x);", f"    q = {cast(v)} * 2.0f;"]))
        if rng.random() < .35:
            call = rng.choice(["call();", "call(a);"])
            lines.append(rng.choice([f"    if (table) {{ {call} }} else {{ {call} }}", f"    if (table) {{\n        {call}\n    }} else {{\n        {call}\n    }}",
                                     f"    if (t) {{ {call} }} else {{ other(); }}", f"    if (f(t)) {{ {call} }} else {{ {call} }}"]))
    if rng.random() < .12:
        lines.insert(1, f"    {ty} {v};")
    if rng.random() < .1:
        lines.insert(3, f"    {v}[0] = 1;")
    src = wrap(rng, NAME, "\n".join(lines), "", "void", "void *table")
    return [src, NAME if rng.random() > .03 else "zz", ""]


FUNCTIONS = {"unsigned_float_arg_unify.variants": lambda rng: variants(rng)[:2]}
