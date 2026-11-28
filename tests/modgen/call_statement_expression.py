"""Generators for call_statement_expression (tests/module_diff.py): stores through computed addresses whose value has calls."""


def stmt(rng):
    lhs = rng.choice(["verts[i].ob[2]", "verts[i].ob[2] = verts[i + 8].ob[2]", "p->x", "*q", "x", "a.b", "arr[k]", "case 1: tbl[j]", "default: *p"])
    op = rng.choice(["=", "=", "+=", "<<=", "==", ">="])
    rhs = rng.choice(["__sinf(angle) * scale[i]", "f(g(x), 2) + h(1)", "sizeof(int) * 3", "M2C_X(1) + k(2)", "({ q(); }) * 2", "a + b", "foo(", "bar(1) + (baz(2))", "x ? y(1) : z(2)", "(int) f(1)"])
    return f"{lhs} {op} {rhs};"


def args(rng):
    name = rng.choice(["f"] * 19 + ["g"])
    body = "\n    ".join(stmt(rng) if rng.random() < .85 else rng.choice(["for (i = 0; i < n; i++) { v[i] = f(i); }", "if (a) b[0] = c(1);", "x = 1;", "asm(\"nop\");" if rng.random() < .3 else "y = 2;"]) for _ in range(rng.randint(1, 10 if rng.random() < .1 else 4)))
    pre = rng.choice(["", "", "#define A 1\n"])
    return [f"{pre}void {name}(void) {{\n    {body}\n}}\n", rng.choice([name] * 19 + ["h"])]


FUNCTIONS = {"call_statement_expression.variants": args}
