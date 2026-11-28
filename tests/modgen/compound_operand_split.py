"""Generators for compound_operand_split (tests/module_diff.py): float and word statements of one binary operation."""
from .wave3_m_common import func

FLOATS = ["v", "dx", "w", "rate", "f"]
WORDS = ["bits", "size", "n", "k"]
OPS = ["*", "/", "+", "-"]
OPERANDS = ["x", "(-x)", "rate", "p->f", "((T *) p)->f", "a[2]", "1.5f", "1e-5f", "y", "f(x)", "-x", "*(float *) q", "v", "(x)", "2"]
BITS = ["row[j]", "~mine[j]", "a", "b", "0xFF", "(u32) c", "x->y", "g(1)"]


def _stmt(rng):
    k = rng.random()
    if k < .55:
        name = rng.choice(FLOATS)
        n = rng.randint(1, 3)
        expr = (" " + rng.choice(OPS) + " ").join(rng.choice(OPERANDS) for _ in range(n + 1))
        if rng.random() < .15:
            expr = rng.choice(["x++ + 1", "a <= b", "x == y", "a ? b : c", "1e+5f * x", "-x * y", "p->f - q", "a += 1"])
        return f"    {name} = {expr};"
    if k < .8:
        name = rng.choice(WORDS)
        expr = rng.choice(BITS) + " " + rng.choice(["&", "|", "^", "&", "&&", "<<"]) + " " + rng.choice(BITS)
        if rng.random() < .2:
            expr += " | " + rng.choice(BITS)
        return f"    {name} = {expr};"
    if k < .93:
        name = rng.choice(WORDS)
        a, b = rng.choice(["(s32) end", "(u32) &start", "arr", "&sym", "& sym", "(int) (a)", "(s32) q[1]", "end", "0x10", "(s32) 5"]), rng.choice(["(s32) start", "arr2", "&sym", "(u32) 4", "x", "(s32) q[2]"])
        return f"    {name} = {a} - {b};"
    return rng.choice(["    foo();", "    if (a)\n        v = x * y;", "    v = x * y;"])


def variants(rng):
    decls = ""
    if rng.random() < .93:
        decls += f"    {rng.choice(['f32', 'float', 'f64', 'double'])} {', '.join(FLOATS[:rng.randint(1, 5)])};\n"
    if rng.random() < .93:
        decls += f"    {rng.choice(['s32', 'u32', 'int', 'unsigned int'])} {', '.join(WORDS[:rng.randint(1, 4)])};\n"
    if rng.random() < .05:
        decls += "    volatile s32 vv;\n"
    pre = rng.choice(["", "extern u8 arr[], arr2[];\nextern u8 sym, end[], start;\n", "extern u8 arr[];\nextern char sym;\n", "extern s32 sym;\n"])
    body = decls + "\n".join(_stmt(rng) for _ in range(rng.randint(1, 5)))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [pre + func(rng, body), name]


FUNCTIONS = {"compound_operand_split.variants": variants}
