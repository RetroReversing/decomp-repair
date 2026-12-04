"""Generators for chain_arm_check_goto: `if / else if / else` chains whose arms end alike (a result flag test jumping to a label, a
return, or two equal statements), with decoys (declarations in the shared ending, labels, case labels, differing endings, nested
chains, names the ending uses declared in the arm, unbraced arms)."""


def pick(rng, items):
    return rng.choice(items)


def ending(rng):
    kind = rng.random()
    if kind < .45:
        return pick(rng, ["if (ok) { goto done; }", "if (ok) goto done;", "if (flag) { goto done; }"])
    if kind < .6:
        return pick(rng, ["return;", "return 1;", "goto done;"])
    if kind < .85:
        return pick(rng, ["step(); step2();", "a = 1; b = 2;", "count++; total += count;"])
    return pick(rng, ["step();", "x = 0;", "int t = 3;", "t = a;", "lab: x = 1;", "case 3: x = 1;", "{ x = 2; }"])


def arm(rng, shared):
    pre = " ".join(pick(rng, ["a = 1;", "work(p);", "q = p + 2;", "int t;", "t = p;", "b = c;"]) for _ in range(rng.randint(0, 3)))
    end = shared if rng.random() < .75 else ending(rng)
    return f"{{ {pre} {end} }}"


def chain(rng, depth=0):
    shared = ending(rng)
    n = rng.randint(2, 5)
    conds = [f"p == {i}" for i in range(n)]
    out = f"if ({conds[0]}) {arm(rng, shared)}"
    for c in conds[1:]:
        out += f" else if ({c}) {arm(rng, shared)}"
    if rng.random() < .7:
        out += f" else {arm(rng, shared)}"
    if depth == 0 and rng.random() < .25:
        out = out.replace("work(p);", "work(p); " + chain(rng, 1), 1)
    return out


def args(rng):
    body = chain(rng)
    if rng.random() < .3:
        body += " " + chain(rng)
    label = "done:" if rng.random() < .9 else "check_0: "
    src = f"int f(int p, int ok) {{ int a, b, c, flag, count, total, x;\n{body}\n{label} return 0; }}"
    if rng.random() < .04:
        src = src.replace("}", "", 1)
    if rng.random() < .04:
        src = src.replace("{ int a", "{\n#define Q 1\n int a", 1)
    if rng.random() < .04:
        src = src.replace("if (p == 0)", "switch (p) { case 1: x = 1; } if (p == 0)", 1)
    return [src, "f" if rng.random() < .97 else "g"]


FUNCTIONS = {"chain_arm_check_goto.variants": args}
