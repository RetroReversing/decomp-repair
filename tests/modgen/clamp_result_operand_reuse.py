"""Generators for clamp_result_operand_reuse (tests/module_diff.py): `x = ...; if (x < N) r = A; else r = B;` with declared locals, register hints, one or two clamps."""

CMP = ["<", ">", "<=", ">="]
TYPES = ["s32", "s32", "u16", "int", "unsigned  int", "f32", "s32 *"]


def clamp(rng, op, res, braces):
    n = rng.choice(["0", "0x10", "255", "100u", "-1", "n"])
    a, b = rng.choice([("x", "5"), ("3", "4"), (res, "1"), ("y + 1", "y")])
    if braces:
        return f"    if ({op} {rng.choice(CMP)} {n}) {{\n        {res} = {a};\n    }} else {{\n        {res} = {b};\n    }}"
    return f"    if ({op} {rng.choice(CMP)} {n})\n        {res} = {a};\n    else\n        {res} = {b};"


def source(rng, name):
    ty = rng.choice(TYPES[:4])
    pairs = [("v", "r"), ("w", "s")][:rng.randint(1, 2)]
    decls = ""
    for v, r in pairs:
        reg = rng.choice(["", "", "register "])
        decls += f"    {reg}{ty} {v};\n    {rng.choice(['', 'register ']) if ty.startswith(('s','u')) else ''}{rng.choice([ty, ty, 'u8', 's32'])} {r};\n"
    body = []
    for v, r in pairs:
        body.append(f"    {v} = foo({rng.choice(['1', 'x'])});")
        if rng.random() < .3:
            body.append("    bar();")
        body.append(clamp(rng, v, r if rng.random() < .93 else v, rng.random() < .5))
        body.append(f"    z = {r} + {rng.choice([r, v, '1'])};" if rng.random() < .8 else f"    {r} = 3;")
    extra = rng.choice(["", "", "    volatile int q;\n"])
    return f"void {name}(void) {{\n{decls}{extra}" + "\n".join(body) + "\n}\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    return [source(rng, name if rng.random() < .95 else "g"), name]


FUNCTIONS = {"clamp_result_operand_reuse.variants": args}
