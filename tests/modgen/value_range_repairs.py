"""Generators for value_range_repairs (tests/module_diff.py): straight-line integer locals assigned from small expressions."""
NAME = "run"

ATOMS = ["(a & 255)", "(a >> 4)", "(b >> 4)", "(a & 15)", "(b & 7)", "(a >> 8)", "(a & 255)", "(b & 1023)", "a", "b", "x", "y", "t", "3", "0x10", "255", "0", "1000", "7", "(a)", "x", "y", "2", "5", "4", "40000", "arg", "2147483647", "0b11", "1_0", "010", "5u"]
OPS = ["+", "-", "*", "&", "<<", ">>", "+", "-", "&", ">>", "|", "/", "%", "^", "<", "&&", "**"]


SAFE_ATOMS = ["(a & 255)", "(a >> 4)", "(b >> 4)", "(b & 7)", "x", "y", "t", "3", "0x10", "2", "5", "100", "(a)"]
SAFE_OPS = ["+", "-", "*", "&", "<<", ">>", "+", "-"]


def expr(rng, depth=0, clean=False):
    if clean:
        if depth > 1 or rng.random() < .5:
            return rng.choice(SAFE_ATOMS)
        e = f"{expr(rng, depth + 1, True)} {rng.choice(SAFE_OPS)} {expr(rng, depth + 1, True)}"
        return f"({e})" if rng.random() < .3 else e
    if depth > 1 or rng.random() < .5:
        return rng.choice(ATOMS)
    e = f"{expr(rng, depth + 1)} {rng.choice(OPS)} {expr(rng, depth + 1)}"
    r = rng.random()
    if r < .25:
        return f"({e})"
    if r < .26:
        return "-" + e
    if r < .27:
        return f"(int)({e})"
    return e


def variants(rng):
    clean = rng.random() < .6
    names = ["x", "y", "t"] if clean else ["x", "y", "a", "b", "t"]
    decls = "".join(f"  int {n};\n" for n in (names if clean else rng.sample(names, rng.randint(1, 4))))
    if rng.random() < .15:
        decls += "  signed int s;\n"
    if rng.random() < .1:
        decls += "  unsigned u;\n"
    stmts = []
    for _ in range(rng.randint(1, 5)):
        k = rng.random() if not clean else rng.random() * .75
        if k < .75:
            stmts.append(f"  {rng.choice(names + ['s'])} = {expr(rng, 0, clean)};")
        elif k < .85:
            stmts.append(f"  return {expr(rng, 0, clean)};")
        elif k < .9:
            stmts.append(f"  {rng.choice(names)} =\n      {expr(rng, 0, clean)};")
        elif k < .93:
            stmts.append("  foo(x);")
        else:
            stmts.append(f"  {rng.choice(names)} = ({expr(rng, 0, clean)}\n   + 1);")
    params = "unsigned short a, short b" if clean and rng.random() < .9 else rng.choice(["unsigned short a, short b", "unsigned short a, short b", "short a, short b", "unsigned short a, int arg", "int a", "signed int a, signed  int b", "void"])
    extra = rng.choice(["", "", "", "", "", "", "", "", "", "\n#define Q 1"])
    header = rng.choice(["", "", "", "", "", "", "extern int g;", "#define Z 1"])
    src = f"int {NAME}({params})\n{{\n{decls}{chr(10).join(stmts)}\n}}{extra if rng.random() < .1 else ''}{chr(10) if rng.random() < .05 else ''}"
    return [src, NAME, header]


FUNCTIONS = {"value_range_repairs.variants": variants}
