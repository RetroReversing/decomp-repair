"""Generators for float_block_normal_form (tests/module_diff.py): functions of f32 locals assigned from loads, sums and
products in m2c's reused-local style (in-place updates, fences `do { } while (0);`, bare blocks, identical-arm guards), a
barrier statement and a tail, plus mutations that break the grammar the port follows or the module's own gates."""
import random

LOCALS = ["a", "b", "c", "v", "o", "off", "top", "lo", "hi", "t_1", "x_2"]
LOADS = ["*((f32 *) (((char *) box) + 0x64))", "(*((f32 *) (((char *) box) + 0x58)))", "*(f32 *)((char *)rect + 4)", "*((f32 *) (((char *) rect) + 0))",
         "*((s32 *) (((char *) box) + 8))"]
CONSTS = ["8.0f", "0.5f", "2", "3.25", "1.0f", "10", ".5f"]


def operand(rng, names, assigned):
    r = rng.random()
    if r < .4 and assigned:
        return rng.choice(sorted(assigned))
    if r < .7:
        return rng.choice(LOADS)
    if r < .85:
        return rng.choice(names)
    return rng.choice(CONSTS)


def rhs(rng, names, assigned):
    r = rng.random()
    if r < .35:
        return rng.choice(LOADS)
    a, b = operand(rng, names, assigned), operand(rng, names, assigned)
    op = rng.choice(["+", "+", "-", "*", "/"])
    if r < .75:
        return f"{a} {op} {b}"
    if r < .9:
        return f"({a} {op} {b}) {rng.choice(['+', '-'])} {operand(rng, names, assigned)}"
    return f"-{a} {op} {b}" if rng.random() < .5 else f"{a}"


def fence(rng, stmt, names):
    k = rng.random()
    if k < .15:
        return f"  do\n  {{\n    {stmt}\n  }}\n  while (0);"
    if k < .25:
        return f"  {{\n    {stmt}\n  }}"
    if k < .35:
        return f"  if ({rng.choice(names)})\n  {{\n    {stmt}\n  }}\n  else\n  {{\n    {stmt}\n  }}"
    return f"  {stmt}"


def source(rng):
    names = rng.sample(LOCALS, rng.randint(3, 7))
    decls = [f"  f32 {n};" for n in names]
    if rng.random() < .15:
        decls.append("  s32 count;")
    if rng.random() < .1:
        decls.append("  f32 *ptr;")
    if rng.random() < .3:
        decls.append("  void *rect;")
        decls.append("  void *box;")
    if rng.random() < .15:
        decls.insert(rng.randrange(len(decls) + 1), "  f32 p1, p2;")
        names += ["p1", "p2"]
    assigned = set()
    body = []
    for _ in range(rng.randint(2, 9)):
        lhs = rng.choice(names)
        if lhs in assigned and rng.random() < .45:
            op = rng.choice(["+=", "-=", "*=", "/=", "+=", "+="])
            right = operand(rng, names, assigned) if rng.random() < .85 else rng.choice(CONSTS)
            stmt = f"{lhs} {op} {right};"
        else:
            stmt = f"{lhs} = {rhs(rng, names, assigned)};"
            assigned.add(lhs)
        body.append(fence(rng, stmt, names))
    tail = []
    if rng.random() < .7:
        a, b = rng.sample(names, 2)
        tail.append(f"  if ({a} < {b})\n  {{\n    {a} = {b};\n  }}")
        if rng.random() < .5:
            tail.append(f"  if ({a})\n  {{\n    {b} = 1.0f;\n  }}\n  else\n  {{\n    {b} = 1.0f;\n  }}")
        if rng.random() < .3:
            tail.append(f"  count = {a};")
    return "void clip(const void *outer, const void *box)\n{\n" + "\n".join(decls) + "\n" + "\n".join(body) + "\n" + "\n".join(tail) + "\n}\n"


MUTATIONS = [("f32 ", "s32 "), ("+ ", "+ g(1) + "), ("0.5f", "0x10"), (" / ", " ** "), (" * ", " // "), ("  f32 ", "  extern f32 "), ("8.0f", "1e3"),
             ("0x64", "0x64[1]"), (" = ", " = (1 and 2) + "), ("2;", "01;"), ("{\n", "{\n  #define Q 1\n"), (" - ", " -- "), ("count", "x"), ("(f32 *)", "(f32 *"),
             ("do\n", "dox\n"), ("else", "else if (1)"), (" + ", " + ()"), (" = ", " = if + "), ("a", "und_ef")]


def args(rng):
    src = source(rng)
    if rng.random() < .3:
        for _ in range(rng.choice([1, 1, 2])):
            old, new = rng.choice(MUTATIONS)
            src = src.replace(old, new, 1)
    return [src, rng.choice(["clip"] * 20 + ["other"])]


FUNCTIONS = {"float_block_normal_form.variants": args}
