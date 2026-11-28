"""Generators for shared_return_tail_merge: an early exit repeating the function's ending, with spoilers (else, goto, labels, differing tails)."""

CONDS = ["p == -1", "p != 0", "a < b", "x >= 3", "p == -1 && q", "!p", "(p == 1)", "f(a, b) > 2", "a = b", "p  <  q", "v->n == 0", "p ? q : r",
         "a << 2 > b", "arr[i == 1] == 3", "p->f <= 4"]
S = ["s->count = 0;", "s->count = 0; s->n = 1;", "*q = 5;", "inline_fn2(p);", "x = 1;"]
MID = ["release(p);\n    s->slot = -1;", "release(p);", "a = 1;\n    b = 2;", "goto out;", "T v;", "int k;\n    k = 1;", "lab:\n    z = 2;", ""]


def ret(rng):
    return rng.choice(["return;", "return 0;", "return x;", "return 1 + a;"])


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    n = rng.randint(1, 3)
    body, shared_pool = [], []
    for _ in range(n):
        st = rng.choice(S)
        r = ret(rng)
        shared = f"{st} {r}"
        shared_pool.append((st, r))
        mid = rng.choice(MID)
        lead = rng.choice(["    ", "\t", ""])
        cond = rng.choice(CONDS)
        tail_st = st if rng.random() < .85 else rng.choice(S)
        tail_r = r if rng.random() < .9 else ret(rng)
        if tail_st.startswith("inline_fn"):
            tail_st = tail_st.replace("fn2", rng.choice(["fn2", "fn23"]))
        extra = rng.choice(["", "", "", " else { y = 0; }"])
        body.append(f"{lead}if ({cond}) {{ {shared} }}{extra}\n{lead}{mid}\n{lead}{tail_st}\n{lead}{tail_r}")
    inner = body[0]
    if n > 1 and rng.random() < .5:
        inner = "if (c) {\n" + body[0] + "\n}\n" + body[1]
    src = rng.choice(["", "#define X 1\n", "int g;\n"]) + f"void {name}(s32 a) {{\n{inner}\n}}\n"
    if rng.random() < .1:
        src = src.replace("\n}", "\n#if 1\n}", 1)
    arch = rng.choice(["mips"] * 8 + ["arm", None])
    return [src, name if rng.random() < .95 else "g", arch]


FUNCTIONS = {"shared_return_tail_merge.variants": args}
