"""Generators for paired_statement_moves: functions of plain statements (assignments, calls, stores, counters, blocks, initialised
declarations) so that single moves, pair moves (exhaustive and sampled), split declarations and call wraps are all reached."""
from . import common

GLOBALS = ["a", "b", "c", "d", "gx", "gy"]
LOCALS = ["i", "j", "k", "t", "u"]
CALLS = ["g(2);", "h(a, 3);", "func_80001000(i);", "g(i);", "k0 = h(1, 2);", "use(t);"]
INTS = ["1", "2", "0x10", "7U", "-3", "5"]


def statement(rng):
    r = rng.random()
    if r < 0.18:
        return f"    {rng.choice(GLOBALS)} = {rng.choice(INTS)};"
    if r < 0.40:
        return f"    {rng.choice(LOCALS)} = {rng.choice(INTS)};"
    if r < 0.50:
        return f"    {rng.choice(LOCALS)} = {rng.choice(GLOBALS + LOCALS)} + {rng.choice(INTS)};"
    if r < 0.58:
        return f"    {rng.choice(GLOBALS)} = {rng.choice(LOCALS)};"
    if r < 0.68:
        return f"    {rng.choice(CALLS)}"
    if r < 0.74:
        return f"    buf[{rng.choice(['0', '1', '2', '0x4', '8'])}] = {rng.choice(LOCALS + INTS)};"
    if r < 0.78:
        return f"    {rng.choice(LOCALS)}++;"
    if r < 0.80:
        return f"    {rng.choice(LOCALS)} += 2;"
    if r < 0.83:
        return f"    {rng.choice(LOCALS)} = *p;"
    if r < 0.85:
        return f"    p->f = {rng.choice(LOCALS)};"
    if r < 0.87:
        return f"    {rng.choice(LOCALS)} = M_MACRO({rng.choice(LOCALS)});"
    if r < 0.90:
        return "    if (n) { " + f"{rng.choice(LOCALS)} = 1; {rng.choice(LOCALS)} = 2;" + " }"
    if r < 0.92:
        return "    while (n) {\n        " + f"{rng.choice(LOCALS)} = 3;\n        {rng.choice(GLOBALS)} = 4;\n    " + "}"
    if r < 0.94:
        return f"lab{rng.randint(0, 2)}:"
    if r < 0.95:
        return "    do { t = 1; u = 2; } while (n);"
    if r < 0.96:
        return f"    {rng.choice(LOCALS)} = n ? 1 : 2;"
    if r < 0.97:
        return f"    {rng.choice(LOCALS)} = h(1), 2;"
    return f"    {rng.choice(LOCALS)} = {rng.choice(LOCALS)} << 2;"


def source(rng, name, many=False):
    n = rng.choice([2, 3, 4, 5, 6, 7, 8, 9, 12]) if not many else rng.randint(10, 40)
    lines = ["extern int a, b, c, d, gx, gy;", "extern char buf[];", "extern void g(int);"]
    if rng.random() < 0.15:
        lines.append("#define M_MACRO(x) (x)")
    lines.append(f"void {name}(int n, int *p) {{")
    for decl in rng.sample(["int i;", "int j;", "int k;", "int t;", "int u;", "int k0;"], rng.randint(2, 5)):
        lines.append("    " + decl)
    if rng.random() < 0.5:
        lines.append("    int w = " + rng.choice(["n + 1", "n * 2", "gx", "0", "u"]) + ";")
        lines.append("    f32 q = " + rng.choice(["i * 2.0f", "sinf(x)", "3.5f"]) + ";")
    if rng.random() < 0.15:
        lines.append("    int z[2] = {1, 2};")
    if rng.random() < 0.2:
        lines.append("    volatile int vv;")
    for _ in range(n):
        lines.append(statement(rng))
    if rng.random() < 0.15:
        lines.append("    return " + rng.choice(LOCALS) + ";")
    lines.append("}")
    text = "\n".join(lines) + ("\n" if rng.random() < .5 else "")
    if rng.random() < 0.03:
        text = text.replace("}", "", 1)
    return text


NAMES = ["f", "func_80001000", "walk"]


def header(rng):
    return rng.choice(["", "", "", "#define M_MACRO(x) (x)\n", "extern int k9;\n"])


def args_variants(rng):
    name = rng.choice(NAMES)
    src = source(rng, name, many=rng.random() < 0.3)
    a = [src, name if rng.random() < 0.95 else "other"]
    r = rng.random()
    if r < 0.5:
        a.append(header(rng))
        if rng.random() < 0.7:
            a.append(rng.choice([5, 10, 64, 200, 3]))
            if rng.random() < 0.7:
                a.append(rng.choice([0, 1, 7, 12345]))
    return a


def args_single(rng):
    name = rng.choice(NAMES)
    a = [source(rng, name, many=rng.random() < 0.2), name]
    if rng.random() < 0.4:
        a += [header(rng)]
        if rng.random() < 0.5:
            a.append(rng.choice([1, 3, 20, 1000]))
    return a


def args_split(rng):
    name = rng.choice(NAMES)
    return [source(rng, name), name]


def wrapped_source(rng, name):
    lines = ["extern int a, b;", "extern void g(int);", f"void {name}(int n) {{", "    int i;", "    int j;", "    int k;"]
    for _ in range(rng.randint(3, 8)):
        r = rng.random()
        if r < 0.45:
            lines.append(f"    {rng.choice(['i', 'j', 'k'])} = {rng.choice(['1', '0x10', '-2', '5U'])};")
        elif r < 0.7:
            lines.append(f"    {rng.choice(['g(i);', 'g(2);', 'h(j, 1);', 'func_80001000(k);'])}")
        elif r < 0.85:
            lines.append(f"    {rng.choice(['a', 'b'])} = {rng.choice(['i', '3'])};")
        else:
            lines.append(f"    {rng.choice(['i', 'j'])}++;")
    lines.append("}")
    return "\n".join(lines) + "\n"


def args_wrapped(rng):
    name = rng.choice(NAMES)
    a = [wrapped_source(rng, name), name]
    if rng.random() < 0.5:
        a += [header(rng), rng.choice([2, 8, 64, 300])]
    return a


FUNCTIONS = {
    "paired_statement_moves.variants": args_variants,
    "paired_statement_moves.single_moves": args_single,
    "paired_statement_moves.split_declarations": args_split,
    "paired_statement_moves.wrapped_call_splits": args_wrapped,
}
