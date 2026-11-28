"""Generators for store_run_post_increment (tests/module_diff.py): runs of consecutive-index stores through a pointer local."""


def run(rng, p):
    n = rng.randint(2, 4)
    out = []
    for k in range(n):
        form = rng.choice(["idx", "idx", "idx", "hex", "pad"])
        if k == 0 and rng.random() < .6:
            lhs = f"*{p}"
        elif form == "hex":
            lhs = f"{p}[0x{k:x}]"
        elif form == "pad":
            lhs = f"{p}[ {k} ]"
        else:
            lhs = f"{p}[{k}]"
        if rng.random() < .04:
            lhs = f"{p}[{k + 1}]"
        out.append(f"{lhs} = {rng.choice(['0x41', 'a', 'b + 1', repr('P'), f'{p}2', 'x'])};")
    return rng.choice([" ", "\n    "]).join(out)


def source(rng):
    p = rng.choice(["p", "dst", "q"])
    decl = rng.choice([f"char *{p};", f"u8 *{p} = buf;", f"s32 *{p};", f"int {p};"] + [f"char *{p};"] * 4)
    pre = rng.choice(["", "x = 1;", "foo();", "{ ", "while (x) {"])
    post = rng.choice(["", "return;", f"bar({p});", "goto end;", "x = 2;"] + [""] * 3)
    close = {"{ ": " }", "while (x) {": " }"}.get(pre, "")
    return f"void f(char *buf, int x) {{\n    {decl}\n    {pre}\n    {run(rng, p)}\n    {post}{close}\n}}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"store_run_post_increment.variants": args}
