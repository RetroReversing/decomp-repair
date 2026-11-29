"""Generators for statement_tree_switch (tests/module_diff.py): nested `if`/`else` trees over one variable (equality, ranges joined with `&&`/`||`, reversed
operands, hex constants), leaves that set values or hold their own `if` on another variable, fall-through trees mixed with plain statements,
and the shapes the repair leaves alone (return, goto, loops, assignments to the variable, other variables in the tree, octal-looking constants)."""
NAME = "func_80001234"
VAR = "state"


def const(rng):
    k = rng.randint(0, 12)
    return rng.choice([str(k), hex(k), f"{k}u", f"0x{k:X}"] if rng.random() < .985 else ["010", str(k)])


def cond(rng):
    a, b = const(rng), const(rng)
    return rng.choice([
        f"{VAR} == {a}", f"{VAR} != {a}", f"{VAR} < {a}", f"{VAR} >= {a}", f"{VAR} > {a}", f"{VAR} <= {a}", f"{a} == {VAR}", f"{a} < {VAR}",
        f"{VAR} >= {a} && {VAR} < {b}", f"{VAR} < {a} || {VAR} > {b}", f"({VAR} == {a})", f"({VAR} == {a} || {VAR} == {b})",
        f"{VAR} != {a} && {VAR} != {b}", f"other == {a}", f"{VAR} == {a} && other", f"{VAR} == -{a}",
    ])


def leaf(rng, ind):
    pad = " " * ind
    stmts = [rng.choice(["x = 1;", "y = 2;", "z++;", "f(x);", "x = y + 1;", "w = 3;"]) for _ in range(rng.randint(0, 2))]
    if rng.random() < .15:
        stmts.append("if (flag) {\n" + pad + "    g();\n" + pad + "}")
    if rng.random() < .05:
        stmts.append(rng.choice(["return;", "break;", f"{VAR} = 2;", "goto end;", "while (x) { x--; }", f"{VAR}++;"]))
    return "".join(f"\n{pad}{s}" for s in stmts)


def tree(rng, depth, ind):
    pad = " " * ind
    out = f"if ({cond(rng)}) {{{leaf(rng, ind + 4)}\n{pad}}}"
    if rng.random() < .85:
        if depth > 0 and rng.random() < .6:
            if rng.random() < .5:
                out += f" else {tree(rng, depth - 1, ind)}"
            else:
                out += f" else {{\n{pad}    {tree(rng, depth - 1, ind + 4)}\n{pad}}}"
        else:
            out += f" else {{{leaf(rng, ind + 4)}\n{pad}}}"
    return out


def variants(rng):
    body = ""
    for _ in range(rng.randint(1, 3)):
        stmt = rng.choice([f"    {tree(rng, rng.randint(0, 3), 4)}\n"] * 3 + ["    h();\n", "    while (n) {\n        " + tree(rng, 2, 8) + "\n        n--;\n    }\n"])
        body += stmt
    src = f"void {NAME}(int {VAR}, int other, int flag, int n) {{\n    int x, y, z, w;\n{body}}}\n"
    return [src, NAME if rng.random() < .97 else "zz"]


FUNCTIONS = {"statement_tree_switch.variants": variants}
