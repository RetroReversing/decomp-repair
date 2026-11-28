"""Generators for loop_condition_invariant_set (tests/module_diff.py): `limit = expr;` straight before a do { } while (limit ...) loop."""


def stmt(rng):
    return rng.choice(["limit = n * 4;", "limit = n + k;", "limit = foo(n);", "limit = n++;", "limit = a[i];", "limit = n ? 1 : 2;", "k = 3;",
                       "i = i + 1;", "limit = limit + 1;", "x = limit;", "limit = p->count;", "limit == 3;", "if (a) { limit = 2; }",
                       "limit = sizeof(int);", "limit = n << 2;"])


def source(rng):
    pre = "\n".join("    " + stmt(rng) for _ in range(rng.randint(1, 3)))
    body = rng.choice(["i++;", "a[i] = 0; i++;", "limit++;", "x = limit;", "n--;", "i += 2;", "k = i;"])
    cond = rng.choice(["i < limit", "limit > i", "i < limit && j", "i < 5", "i < limit + k", "(limit)"])
    decl = rng.choice(["int limit, i;", "int limit;\n    int i;", "s32 limit;"])
    loop = f"do {{\n        {body}\n    }} while ({cond});"
    mid = rng.choice(["", "", "    j = 1;\n", "    i = 0;\n", "{\n"])
    close = "    }\n" if mid.startswith("{") else ""
    return f"void f(int n) {{\n    {decl}\n{pre}\n{mid}    {loop}\n{close}}}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"loop_condition_invariant_set.variants": args}
