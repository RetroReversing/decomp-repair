"""Generators for identical_float_guard: mips functions with initialised f64/f32 locals (or float parameters) as `if (x) {A} else {A}`
guards with identical arms, with decoys (differing arms, uninitialised or conditionally initialised locals, escapes, volatile, labels,
macros)."""


def pick(rng, items):
    return rng.choice(items)


def arm(rng):
    return pick(rng, ["work();", "work(scale);", "a = b + 1;", "use(x);", "step(); step2();", "work();", "work(scale);", "a = b + 1;", "goto out;", "return;", "int t; t = 1;", "label:;", "x = y;"])


def function(rng):
    params = pick(rng, ["f32 x", "f32 x, f32 y", "float x", "f32 x, int n", "f32 x, f32 y, int n", "int n", "f64 d, int n"])
    decls, inits = [], []
    names = []
    for name, ty in [pick(rng, [("wide", "f64"), ("dd", "double")])] + rng.sample([("scale", "f32"), ("ff", "float"), ("k", "f32")], rng.randint(0, 2)):
        decls.append(f"{ty} {name};" if rng.random() < .96 else f"volatile {ty} {name};")
        names.append(name)
        r = rng.random()
        if r < .88:
            inits.append(f"{name} = {pick(rng, ['(f64) x', 'x * 0.2f', '1.0', 'x', 'y + 1'])};")
        elif r < .96:
            inits.append(f"if (n) {{ {name} = x; }}")
    guard_pool = names + ["x"] * 5 + ["y", "d", "n"]
    pieces = []
    for _ in range(rng.randint(1, 3)):
        guard = pick(rng, guard_pool)
        a = arm(rng)
        b = a if rng.random() < .9 else arm(rng)
        pieces.append(f"if ({guard}) {{ {a} }} else {{ {b} }}")
    body = "\n".join(pieces)
    if rng.random() < .6:
        body = f"do {{ {body} }} while (more());"
    extra = pick(rng, ["", "", "", f"use(&{names[0]});", "x = x;", "asm(\"nop\");", "step();"])
    return f"void f({params}) {{\n" + "\n".join(decls) + "\n" + "\n".join(inits) + "\n" + extra + "\n" + body + "\n}\n"


HEADERS = [""] * 14 + [ "#define f64 double\n", "#define work() w()\n", "#pragma STDC FENV_ACCESS ON\n", "#define scale 2\n", "typedef double f64;\n"]


def args(rng):
    src = function(rng)
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, "f" if rng.random() < .97 else "g", pick(rng, HEADERS), "mips" if rng.random() < .93 else pick(rng, ["ppc", None])]


FUNCTIONS = {"identical_float_guard.variants": args}
