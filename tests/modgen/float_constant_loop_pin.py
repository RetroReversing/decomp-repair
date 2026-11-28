"""Generators for float_constant_loop_pin: loops with float literals as operands, with target assembly with or without `mtc1`."""


def lit(rng):
    return rng.choice(["0.0f", "0.0f", "1.0f", "0.005f", ".5", "2.", "1e3f", "3.5", "1.0F"])


def stmt(rng):
    a, b = lit(rng), lit(rng)
    return rng.choice([f"if (x >= {a}) {{ y = 1; }}", f"y = x * {a};", f"t += {a};", f"if (t < b + {a}) z();", f"s = {a};", f"r = {a} + x;", f"r = x - {a};",
                       f"q = x <<{a};", f"if ({a} == x) {{}}", f"w = -{a};", f"u = x / {a} - {b};", f"p->v = {a};", f"v = a->{a};"])


def args(rng):
    name = rng.choice(["f"] * 12 + ["g"])
    loops = []
    for _ in range(rng.randint(1, 3)):
        body = "\n        ".join(stmt(rng) for _ in range(rng.randint(1, 3)))
        loops.append(rng.choice([f"for (i = 0; i < n; i++) {{\n        {body}\n    }}", f"while (n--) {{\n        {body}\n    }}",
                                 f"do {{\n        {body}\n    }} while (n);", f"for (; t < end; t += {lit(rng)}) {{\n        {body}\n    }}"]))
    top = rng.choice(["", "", f"    f32 a = {lit(rng)};\n", "    x = 1.0f * 2;\n"])
    if rng.random() < .2:
        loops = [f"    {{\n    {l}\n    }}" for l in loops]
        loops = [l.strip() for l in loops]
    extra = rng.choice(["", "", "    int __repair_pin_0;\n"])
    src = f"void {name}(int n) {{\n{extra}{top}    " + "\n    ".join(loops) + "\n}\n"
    asm = rng.choice([None, None, "mtc1 $zero, $f0\n", "nop\n", "", "lwc1 $f0, 0($a0)\nmtc1 $zero, $f2"])
    return [src, name if rng.random() < .95 else "h"] + ([asm] if asm is not None else [])


FUNCTIONS = {"float_constant_loop_pin.variants": args}
