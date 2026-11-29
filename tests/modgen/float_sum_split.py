"""Generators for float_sum_split: `F = F + call(F) * k;` float field updates in M2C and printed dialects."""

HEADER = "s32 angleDelta12();\n"
F = "M2C_FIELD(arg0, f32 *, 0x40)"
P = "*((f32 *) (((char *) arg0) + 64))"


def stmt(rng):
    field = rng.choice([F] * 4 + [P, "x", "arg0->f"])
    other = rng.choice([field] * 8 + [F.replace("0x40", "0x44"), "y"])
    arg = field if rng.random() < .85 else other
    call = rng.choice([f"angleDelta12((s32) {arg})", f"angleDelta12((int) {arg})", f"angleDelta12({arg})", f"(f32) angleDelta12((s32) {arg})", "3", f"angleDelta12((s32) {arg}, 1)"])
    fac = rng.choice(["(f32) arg2", "arg2", "(float) arg2", "arg2 + 1", "g(arg2)", "2.0f", "(f32)arg2"])
    prod = rng.choice([f"({call} * {fac})", f"{call} * {fac}", f"{fac} * {call}", f"({fac} * {call})"])
    sp = rng.choice([" ", "", "  "])
    form = rng.random()
    if form < .5:
        s = f"{field} = {prod}{sp}+{sp}{other};"
    elif form < .85:
        s = f"{field} = {other}{sp}+{sp}{prod};"
    elif form < .9:
        s = f"{field} = ({other} + {prod});"
    elif form < .95:
        s = f"{field} += {prod};"
    else:
        s = f"{field} = {other} - {prod};"
    return s


def args(rng):
    body = [stmt(rng)]
    if rng.random() < .25:
        body.insert(0, rng.choice(["touch();", "s32 q = 1;", "if (arg1) { x = 1; }"]))
    if rng.random() < .15:
        body.append(stmt(rng))
    types = rng.choice(["void *arg0, s32 arg1, f32 arg2"] * 6 + ["f32 *arg0, s32 arg1, f32 arg2", "void *arg0"])
    src = HEADER + f"void f({types}) {{\n" + "".join(f"    {b}\n" for b in body) + "}\n"
    x = rng.random()
    if x < .05:
        src = src.replace("void f(", "volatile int v;\nvoid f(").replace("{\n", "{\n    volatile int w;\n", 1)
    elif x < .1:
        src = src.replace("    ", "    d_split = 0;\n    ", 1)
    elif x < .14:
        src = "f32 angleDelta12();\n" + src
    arch = rng.choice(["mips"] * 20 + ["ppc", None])
    return [src, "f" if rng.random() < .97 else "g", arch, "", ""]


FUNCTIONS = {"float_sum_split.variants": args}
