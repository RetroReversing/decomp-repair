"""Generators for narrow_step_test (tests/module_diff.py): if conditions that are a cast of a prefix step, plus near misses and other statements."""

PLACES = ["c->timer", "*p", "p[1]", "s.count", "a->b.c", "arr[i + 1]", "q->x[2]", "*q->v", "n", "c . timer", "p [ 0 ]", "m->a[j]->b"]
KINDS = ["s16", "u16", "s8", "u8"]
TESTS = ["== 0", "!= 0", "<= 0", "< 0", ">= 0", "> 0", "", "==0", "== 1", "&& c->on"]


def condition(rng):
    kind, step, place = rng.choice(KINDS), rng.choice(["--", "++"]), rng.choice(PLACES)
    ws = lambda: rng.choice(["", " ", "  "])
    test = rng.choice(TESTS[:7] if rng.random() < .85 else TESTS)
    if rng.random() < .1:
        return f"({kind}){ws()}({step}{place}){ws()}{test}"
    if rng.random() < .05:
        return f"{rng.choice(['(s16)', '', '(s32)'])}{step}{place} {test}"
    if rng.random() < .05:
        return f"({kind}) ({step}{place} {test}"  # unbalanced open
    return f"({kind}){ws()}{step}{ws()}{place}{ws()}{test}"


def source(rng):
    parts = []
    for _ in range(rng.randint(1, 3)):
        cond = condition(rng)
        form = rng.choice([f"if ({cond})\n  {{\n    g();\n  }}", f"if ({cond}) g();", f"if (*p) g(); else if ({cond}) g();",
                           f"x = 1; if ({cond}) {{ g(); }}", f"{{ if ({cond}) h(); }}", f"while (x) if ({cond}) g();",
                           f"if (a && ({cond})) g();", f"if (/* c */ {cond}) g();", f"  if ({cond}) g();"])
        parts.append(form)
    sep = rng.choice(["\n  ", "\n", " ", "\n\t"])
    pre = rng.choice(["", "", "int z;\n", "#define K 1\n"])
    sig = rng.choice(["void f(Ctl *c) {", "void f(u8 *p){", "int f(int n) {"])
    return pre + sig + sep + sep.join(parts) + sep + "}" + rng.choice(["", "\n"])


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"narrow_step_test.variants": args}
