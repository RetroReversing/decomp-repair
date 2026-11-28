"""Generators for sink_float_constant_past_call: functions with `f32 x; x = 1.5f; y = call(...)` pairs, plus the escapes and macros that stop it."""
from . import common

NAMES = ["f", "func_80001234", "foo"]


def source(rng, name):
    n = rng.randint(1, 3)
    locs = ["x", "y", "z"][:n + 1] if rng.random() < .5 else ["x", "y"]
    lines = [f"    f32 {v};" for v in locs if rng.random() < .93]
    for _ in range(rng.randint(1, 2)):
        v = rng.choice(locs)
        k = rng.random()
        if k < .8:
            v = "x" if rng.random() < .85 else v
            lines.append(f"    {v} = {rng.choice(['-0.05f', '1.5F', '2.f', '3.0f', '3.0f', '1.5F', '4', '0.5'])};")
            call = rng.choice(["y = compute(2) * 3.0f;", "z = sinf(w);", "y = compute(2) * 3.0f;", "y = f(1);", "y = compute(2) * 3.0f;", f"w = compute({rng.choice(locs)});", "y = 3;", "y = compute(2) * 3.0f; /* c */"])
            lines.append("    " + call)
        elif k < .7:
            lines.append(rng.choice(["    consume(x, y);", "    consume(x, y);", f"    consume(&{v}, y);", "    volatile int q;", "    // note", "    x = x;"]))
        else:
            lines.append("    " + common.c_text(rng, 4))
    ws = rng.choice(["\n", "\n", "\r\n"])
    return f"void {name}(void) {{\n" + "\n".join(lines) + "\n}\n" if ws == "\n" else f"void {name}(void) {{\n" + "\r\n".join(lines) + "\r\n}\n"


def args(rng):
    name = rng.choice(NAMES)
    header = rng.choice(["", "", "", "typedef volatile float f32;", "#define f32 float", "#define x 1", "typedef float f32;"])
    return [source(rng, name if rng.random() < .93 else "other"), name, header]


def args2(rng):
    return args(rng)[:2]


FUNCTIONS = {"sink_float_constant_past_call.variants": args}
