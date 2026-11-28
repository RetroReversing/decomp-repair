"""Generators for arm_block_support (tests/module_diff.py): comment-blanked C functions with if/else chains, loops and declarations."""
from decomprepair import arm_block_support as abs_

SIMPLE = ["x = 1;", "y = foo(x, 2);", "*p = 0;", "s32 a, *b;", "return;", "var_a1 = arg0->unk4;", "temp_v0 = bar();", "u8 *q;", "break;", "g(a[2]);", "x++;", "a = (b + c) * d;"]
CONDS = ["x == 0", "(a < b) && c", "foo(x)", "arg0[1] != 2", "!p", "x"]


def block(rng, depth=0, bad=0.0):
    out = []
    for _ in range(rng.randint(0, 4)):
        k = rng.random()
        if depth < 3 and k < .3:
            out.append(chain(rng, depth + 1, bad))
        elif depth < 3 and k < .38:
            out.append("while (%s) {%s}" % (rng.choice(CONDS), block(rng, depth + 1, bad)))
        elif depth < 3 and k < .45:
            out.append("do {%s} while (%s);" % (block(rng, depth + 1, bad), rng.choice(CONDS)))
        elif depth < 3 and k < .5:
            out.append("for (i = 0; i < 4; i++) {%s}" % block(rng, depth + 1, bad))
        elif depth < 3 and k < .53:
            out.append("switch (x) { case 1: y = 2; break; default: break; }")
        else:
            out.append(rng.choice(SIMPLE))
    sep = rng.choice(["\n", " ", "\n    ", "\t"])
    return sep + sep.join(out) + sep


def chain(rng, depth, bad):
    parts = ["if (%s) {%s}" % (rng.choice(CONDS), block(rng, depth, bad))]
    for _ in range(rng.choice([0, 1, 1, 2, 3])):
        parts.append(rng.choice([" else if (%s) {%%s}" % rng.choice(CONDS), " else {%s}"]) % block(rng, depth, bad)
                     if rng.random() > .1 else " else x = 1;")
    return "".join(parts)


def function(rng):
    decls = "\n".join(rng.choice(["s32 a, *b;", "u8 *p;", "const struct S *q, r[4], **z;", "unsigned int x;", "f32 y = 0;", "int i, j;", "struct T *t;", "a;", "volatile u16 v, *w;", "register s32 k;"])
                      for _ in range(rng.randint(0, 5)))
    text = "void func(s32 *arg0) {\n" + decls + "\n" + block(rng) + "}\n"
    if rng.random() < .05:
        text = text.replace("}", "", 1) if rng.random() < .5 else text + "}"
    if rng.random() < .05:
        text = text.replace("{", "(", 1)
    return text


def indexes(rng, text):
    n = len(text)
    k = rng.random()
    if k < .75:
        lo, hi = 0, n
    elif k < .9:
        lo = rng.randint(0, n)
        hi = rng.randint(lo, n)
    else:
        lo, hi = rng.randint(-2, n), rng.randint(0, n + 3)
    return lo, hi


def brace_pairs(rng):
    t = function(rng)
    return [t, *indexes(rng, t)]


def statements(rng):
    t = function(rng)
    lo, hi = indexes(rng, t)
    if rng.random() < .5:  # the body between the function's braces
        lo = t.find("{") + 1
        hi = t.rfind("}") if t.rfind("}") > lo else len(t)
    return [t, lo, hi]


def pairs_by_close(text):
    stack, found = [], {}
    for at, c in enumerate(text):
        if c == "{":
            stack.append(at)
        elif c == "}" and stack:
            found[at] = stack.pop()
    return found


def arm_chain(rng):
    t = function(rng)
    pairs = pairs_by_close(t)
    close = rng.choice(list(pairs)) if pairs and rng.random() < .93 else rng.randint(0, len(t))
    if rng.random() < .05:  # an incomplete table
        pairs = dict(list(pairs.items())[:rng.randint(0, len(pairs))])
    return [t, pairs, close]


def line_start(rng):
    t = function(rng)
    return [t, rng.choice([0, 1, len(t), len(t) + 3, rng.randint(0, max(len(t), 1)), rng.randint(0, max(len(t), 1)), rng.randint(0, max(len(t), 1)), rng.randint(0, max(len(t), 1))] if rng.random() > .02 else [-1])]


def local_declaration(rng):
    t = function(rng)
    names = ["a", "b", "p", "q", "r", "z", "x", "y", "i", "j", "t", "v", "w", "k", "nothing", "arg0", ""]
    opening = t.find("{") if rng.random() < .9 else rng.randint(0, len(t) + 2)
    return [t, opening, rng.choice(names)]


def mentions(rng):
    t = function(rng)
    return [t, rng.choice(["x", "a", "foo", "bar", "p", "arg0", "a.b", "$", "s32", "y", "g"])]


FUNCTIONS = {
    "arm_block_support.brace_pairs": brace_pairs,
    "arm_block_support.statements": statements,
    "arm_block_support.arm_chain": arm_chain,
    "arm_block_support.line_start": line_start,
    "arm_block_support.indentation": line_start,
    "arm_block_support.local_declaration": local_declaration,
    "arm_block_support.mentions": mentions,
}
WRAPPERS = {
    "arm_block_support.brace_pairs": lambda t, lo, hi: (lambda r: r if r is None or r is NotImplemented else [[k, v] for k, v in r.items()])(
        abs_._python_brace_pairs(t, lo, hi) if 0 <= lo and hi <= len(t) else NotImplemented),
    "arm_block_support.statements": lambda t, lo, hi: abs_.statements(t, lo, hi) if 0 <= lo and hi <= len(t) else NotImplemented,
    "arm_block_support.line_start": lambda t, at: abs_.line_start(t, at) if at >= 0 else NotImplemented,
    "arm_block_support.indentation": lambda t, at: abs_.indentation(t, at) if at >= 0 else NotImplemented,
}
