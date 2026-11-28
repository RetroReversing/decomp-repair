"""Generators for narrowed_call_argument_repairs.variants: prototypes with narrow parameters and calls casting to them."""
from . import common

NARROW = ["u8", "s8", "u16", "s16"]
OTHER = ["s32", "u32", "int", "f32", "void *", "u8 *"]
CALLEES = ["foo", "func_80001000", "bar"]


def proto(rng, callee):
    n = rng.randint(1, 3)
    ps = [rng.choice(NARROW * 3 + OTHER) for _ in range(n)]
    sp = rng.choice(["", " ", "  "])
    text = (", " if rng.random() < .8 else ",").join(f"{sp}{p}{sp}" if rng.random() < .3 else p for p in ps)
    if rng.random() < .05:
        text = "void"
    pre = rng.choice(["", "", "extern ", "void ", "s32 ", "static void "]) if rng.random() < .3 else ""
    return f"{pre}void {callee}({text});" if not pre else f"{pre}{callee}({text});", n


def arg(rng):
    k = rng.random()
    t = rng.choice(NARROW * 3 + ["s32", "f32"])
    sp = rng.choice(["", " "])
    if k < .5:
        return f"({sp}{t}{sp}) M2C_FIELD(p, s32 *, 0x14)"
    if k < .65:
        return f"({t}) x"
    if k < .75:
        return f"({t}){rng.choice(['a', 'b + (1, 2)', 'arr[1]'])}"
    if k < .85:
        return rng.choice(["x", "0", "M2C_FIELD(p, s32 *, 4)", "g(1, 2)"])
    return f"{sp}({t}) bar(1, (2, 3)){sp}"


def call(rng, callee):
    n = rng.randint(1, 4)
    return f"    {callee}({', '.join(arg(rng) for _ in range(n))});"


def source(rng):
    callees = rng.sample(CALLEES, rng.randint(1, 3))
    head = []
    for c in callees:
        head.append(proto(rng, c)[0])
    body = [call(rng, rng.choice(callees)) if rng.random() < .85 else "    " + common.c_text(rng, 4) for _ in range(rng.randint(1, 5))]
    if rng.random() < .1:
        head.append("void f(void);")  # a prototype of the function itself
    fn = "void f(void) {\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .15:  # prototypes after the function too
        return fn + "\n".join(head) + "\n"
    return "\n".join(head) + "\n" + fn


def variants(rng):
    return [source(rng), "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"narrowed_call_argument_repairs.variants": variants}
