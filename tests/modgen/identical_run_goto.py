"""Generators for identical_run_goto (tests/module_diff.py): state machine arms sharing runs of statements."""
from . import common

NAMES = ["f", "func_80001000", "step"]
STMTS = ["a = 1;", "b = 2;", "s = 2;", "flags |= 0x10;", "state->count = state->count + 1;", "gTable[idx] = 0;", "x = y + z;",
         "tmp = *(u8 *) ptr;", "func_80002000(a, b);"]
SPOILERS = ["int q = 3;", "lbl:", "return 1;", "goto out;", "while (x) {", "u32 v;", "// c", "#if 1", "case 3:", "do { x++; } while (0);"]


def run(rng):
    n = rng.randint(1, 6)
    return rng.sample(STMTS, min(n, len(STMTS)))


def arm(rng, case, shared, ind, with_if):
    cond = rng.choice(["ready", "go", "x > 3", "a == b"])
    body = list(shared)
    if rng.random() < .1:
        body.insert(rng.randint(0, len(body)), rng.choice(SPOILERS))
    pad = ind * (3 if with_if else 2)
    lines = [f"{ind}case {case}:"]
    if with_if:
        lines.append(f"{ind*2}if ({cond}) {{")
    lines += [pad + b for b in body]
    if with_if:
        lines.append(f"{ind*2}}}")
    if rng.random() < .15:
        lines.append(f"{ind*2}x = 1;")
    lines.append(f"{ind*2}break;")
    return "\n".join(lines)


def source(rng, name):
    ind = rng.choice(["    ", "  ", "\t", "    "])
    shared = [run(rng) for _ in range(rng.randint(1, 2))]
    arms = []
    case = 0
    for _ in range(rng.randint(2, 5)):
        s = list(rng.choice(shared)) if rng.random() < .8 else run(rng)
        if rng.random() < .15 and len(s) > 2:
            s = s[:-1] + ["  " + s[-1]]  # whitespace-only difference
        arms.append(arm(rng, case, s, ind, rng.random() < .8))
        case += 1
    body = "\n".join(arms)
    pre = rng.choice(["", "  tmp = 0;\n", "  if (a) {\n    b = 1;\n  }\n"])
    if rng.random() < .1:
        body = body.replace("break;", "break;\n" + ind * 2 + "/* x */", 1)
    return f"void {name}(void) {{\n{pre}  switch (state) {{\n{body}\n  }}\n}}\n"


def variants(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .97 else "zz"), name]


FUNCTIONS = {"identical_run_goto.variants": variants}
