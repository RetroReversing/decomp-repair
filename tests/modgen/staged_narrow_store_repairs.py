"""Generators for staged_narrow_store_repairs (tests/module_diff.py): runs of `lvalue = (narrow) expr;` stores in a function body, split by other lines."""
NAME = "func_80001234"


def store(rng):
    lhs = rng.choice(["locals.a", "locals.b", "p->x", "*q", "arr[2]", "s->t.u", "plain", "(*r).w", "a[i] ", "x == y"])
    ty = rng.choice(["s16", "u16", "s8", "u8", "short", "signed short", "unsigned  char", "char", "int", "s32"])
    ex = rng.choice(["(s32) x", "y", "z + 1", "f(a, b)", "(s32) (f32) w", "a = b"])
    ind = rng.choice(["    ", "    ", "\t", "  ", ""])
    op = rng.choice(["="] * 10 + ["=="])
    return f"{ind}{lhs} {op} ({ty}) {ex};" + rng.choice(["", "", "", "  ", " // c"])


def args(rng):
    lines = []
    for _ in range(rng.randint(1, 7)):
        r = rng.random()
        lines.append(store(rng) if r < .6 else rng.choice(["    foo(1);", "", "    if (x) {", "    }", "    int t;", "    /* c */"]))
    brace = rng.choice([" {\n", " {\n", " { s32 k;\n", " {"])
    if brace == " {":
        lines[0] = "    " + lines[0].strip()
        brace = " { "
    mark = "\n    __repair_narrow_9 = 0;" if rng.random() < .03 else ""
    return [f"void {NAME}(void){brace}" + "\n".join(lines) + mark + "\n}\n", NAME if rng.random() < .96 else "zz"]


FUNCTIONS = {"staged_narrow_store_repairs.variants": args}
