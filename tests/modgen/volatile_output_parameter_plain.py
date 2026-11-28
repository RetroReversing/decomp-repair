"""Generators for volatile_output_parameter_plain (tests/module_diff.py): functions with volatile pointer parameters."""
from . import common

PARAMS = ["volatile Segment *out", "volatile  struct Foo *out", "volatile unsigned int *p", "volatile s32 *q", "volatile Vtx*v", "volatile u8 * buf",
          "s32 arg0", "f32 x", "volatile Segment *", "volatile struct Foo bar *out", "volatile const s32 *c", "volatile signed char *s"]
USES = ["{n}->field = 1;", "{n}->a.b = x;", "{n}[2] = y;", "{n}[x][y] = 3;", "*{n} = 5;", "x = {n}->field;", "f({n});", "{n}++;", "if ({n} == 0) {{}}",
        "{n}->f == 1;", "y = *{n};", "*{n} += 1;", "{n}->x = {n}->y;", "s.{n} = 1;", "z->{n} = 2;", "return {n};", "{n}->a = 1; {n}->b = 2;", "*({n}) = 1;"]


def pname(p):
    return p.replace("*", " ").split()[-1]


def source(rng):
    k = rng.randint(1, 3)
    params = [rng.choice(PARAMS) for _ in range(k)]
    names = [pname(p) for p in params]
    # the generated names collide with keywords for bare-type params; keep them anyway, the Python decides
    body = "\n    ".join(rng.choice(USES).format(n=rng.choice(names)) if rng.random() < .85 else common.c_text(rng, 3) for _ in range(rng.randint(0, 5)))
    head = f"void func_80001000({', '.join(params)})" + rng.choice([" {", "{", " {", "\n{", " ;{"])
    out = head + "\n    " + body + "\n}\n"
    if rng.random() < .3:
        out = "void func_80002000(volatile Segment *out) {\n    out->a = 1;\n}\n" + out
    return out


def variants(rng):
    return [source(rng), rng.choice(["func_80001000"] * 6 + ["func_80002000", "missing"])]


FUNCTIONS = {"volatile_output_parameter_plain.variants": variants}
