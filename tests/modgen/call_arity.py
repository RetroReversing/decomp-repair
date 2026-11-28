"""Generators for call_arity (tests/module_diff.py): bodies calling functions whose header prototype takes another number of arguments (or varargs, typedef'd, shadowed, unreadable)."""
NAME = "func_80001234"
CALLEES = ["foo", "bar", "baz", "osSetEventMesg", "g"]


def header(rng):
    out = []
    for c in CALLEES:
        r = rng.random()
        if r < .15:
            continue
        n = rng.choice([0, 1, 2, 3])
        params = "void" if n == 0 else ", ".join(rng.choice(["s32 a", "u8 *p", "f32", "int x", "unsigned int"]) for _ in range(n))
        if rng.random() < .1:
            params = rng.choice(["", "s32 a, ...", "Foo x", "s32 a = 1"])
        out.append(f"{rng.choice(['', 'extern ', 'static '])}{rng.choice(['void', 's32', 'u8 *'])} {c}({params});")
        if rng.random() < .1:
            out.append(f"s32 {c}(s32 a);")
    text = "\n".join(out)
    if rng.random() < .05:
        text += rng.choice(["\n#define X 1", "\nclass A", "\nint q("])
    if rng.random() < .05:
        text = "/* c */ " + text + " // end"
    return text


def arg(rng):
    return rng.choice(["0", "x", "a + 1", "f(1, 2)", "p[3]", "(s32)y", '"s,t"', "{1,2}", "arr[1,2]", "q->r"])


def body(rng):
    lines = []
    for _ in range(rng.randint(1, 5)):
        c = rng.choice(CALLEES)
        n = rng.choice([0, 1, 1, 2, 2, 3, 4])
        args = rng.choice(["", " "]).join([""]) + ", ".join(arg(rng) for _ in range(n))
        form = rng.choice(["{c}({a});"] * 8 + ["x = {c} ( {a} ) ;", "if (y) {c}({a});", "{c}({a}", "p->{c}({a});", "t = &{c};", "{c}(\n  {a}\n);"])
        lines.append("    " + form.format(c=c, a=args))
    if rng.random() < .1:
        lines.insert(0, f"    s32 {rng.choice(CALLEES)};")
    return "\n".join(lines)


def args(rng):
    return [f"void {NAME}(s32 a) {{\n{body(rng)}\n}}\n", NAME if rng.random() < .96 else "zz", header(rng)]


FUNCTIONS = {"call_arity.variants": args, "call_arity.fit": args}
