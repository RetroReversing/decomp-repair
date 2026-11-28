"""Generators for later_test_sum_stage (tests/module_diff.py)."""
NAME = "func_80001234"
HEADERS = ["struct Node { u32 start; s32 size; void *next; unsigned int len, flags; };",
           "typedef struct { f32 start; u8 size; } Node;", "", "struct Node { char *size; s32 start; };"]


def variants(rng):
    lines = ["    Node *p = arg0;"]
    for _ in range(rng.randint(1, 3)):
        m1 = rng.choice(["start", "size"])
        m2 = rng.choice(["start", "size", "len"])
        base2 = rng.choice(["p", "p", "p", "q"])
        k = rng.choice(["0x400", "16", "8U"])
        first = rng.choice(["if (addr < p->%s) break;" % m1, "if (addr < p->%s) return 0;" % m1,
                            "if (a < b) { continue; }", "if (addr < p->%s) { goto out; }" % m1, "if (a) x = 1;"])
        sumexpr = rng.choice(["%s->%s + %s" % (base2, m2, k), "%s + %s->%s" % (k, base2, m2), "%s->%s - %s" % (base2, m2, k),
                              "(%s->%s) + %s" % (base2, m2, k), "%s->%s + %s * 2" % (base2, m2, k)])
        cond = rng.choice(["end <= %s", "%s > end", "end <= %s", "%s > end", "end <= %s && ok", "end <= %s || z", "(e = %s) > 1"]) % sumexpr
        kw = rng.choice(["else if", "if", "else  if"])
        lines.append("    " + first)
        lines.append("    %s (%s) {\n        y = 1;\n    }" % (kw, cond))
        if rng.random() < .2:
            lines.insert(1, "    s32 start;")
    pre = rng.choice(["", "", "", "", "", "volatile int v;\n"])
    src = "%svoid %s(Node *arg0, Node *q) {\n%s\n}\n" % (pre, NAME, "\n".join(lines))
    if rng.random() < .05:
        src = src.replace("end", "__stage_sum", 1)
    return [src, NAME if rng.random() < .95 else "zz", rng.choice(HEADERS[:1] * 3 + HEADERS)]


FUNCTIONS = {"later_test_sum_stage.variants": variants}
