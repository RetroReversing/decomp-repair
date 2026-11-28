"""Generators for case_label_copies (tests/module_diff.py): switch statements with runs of case labels sharing a body."""
from . import common

BODIES = ["if (x) { p->state = y; }", "p->a = 1;", "foo(1); bar();", "y = (x ? 1 : 2);", "{ int t = 3; p->b = t; }", "goto out;",
          "static int z;", "lab: p->c = 2;", "switch (y) { case 1: break; }", "p->s = \"a:b\";"]
ENDS = ["break;", "break;", "return;", "return x + 1;", "continue;", "return"]


def source(rng):
    ind = "    "
    out = ["void f(int x, int y, S *p) {", ind + "switch (x) {"]
    for _ in range(rng.randint(1, 4)):
        n = rng.choice([1, 2, 2, 3, 3, 4, 7])
        labels = rng.sample(range(0, 20), n) if rng.random() < .9 else [3] * n
        sep = rng.choice([" ", "\n" + ind * 2, " "])
        run = sep.join(f"case {v}:" for v in labels)
        if rng.random() < .1:
            run += " default:"
        body = rng.choice(BODIES[:5] * 3 + BODIES)
        end = rng.choice(ENDS)
        out.append(f"{ind * 2}{run} {body} {end}")
        if rng.random() < .15:
            out.append(common.c_text(rng, 4))
    out.append(ind + "}")
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"case_label_copies.variants": variants}
