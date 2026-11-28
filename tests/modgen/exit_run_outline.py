"""Generators for exit_run_outline.variants: functions whose `if` bodies or block tails end in `return`."""


def run(rng, depth):
    stmts = [rng.choice(["p = get(o);", "drift(o);", "work(p);", "x = x + 1;", "o->state = 2;", "foo(a, b);", "s32 loc = 4;",
                         "u8 *q = p;", "if (p) { bar(); }", "label_x: y = 1;", "break;", "case 3: z();", "continue;", "q = loc;"])
             for _ in range(rng.randint(1, 4))]
    return stmts


def block(rng, depth, ret):
    lines = []
    for _ in range(rng.randint(1, 3)):
        lines.append(rng.choice(["p = get(o);", "work(p);", "o->n++;", "s32 t;", "t = p ? 1 : 2;", "foo(1, 2);"]))
    if depth < 2 and rng.random() < .7:
        inner = block(rng, depth + 1, ret)
        lines.append(f"if (p == NULL) {{ {' '.join(run(rng, depth))} {ret} }}" if rng.random() < .4 else f"if (n < {rng.randint(3, 300)}) {{\n{inner}\n}}")
    if rng.random() < .8:
        lines += run(rng, depth)[: rng.randint(0, 3)]
    lines.append(ret)
    return "\n".join("    " * (depth + 1) + line for line in lines)


def source(rng):
    void = rng.random() < .6
    ret = "return;" if void else rng.choice(["return 0;", "return x;", "return;"])
    if rng.random() < .2:
        ret = rng.choice(["return -1;", "return (a ? 1 : 2);"])
    body = block(rng, 0, ret)
    tail = rng.choice(["", "", "    o->state = 2;\n    " + ret.replace("return;", "return;"), "    done: " + ret, "    repair_exit: x = 1;\n    " + ret])
    ty = "void" if void else "s32"
    if rng.random() < .1:
        tail = tail.replace("    ", "  ")
    src = f"{ty} f(s32 n, void *o) {{\n    s32 x;\n    u8 *p;\n{body}\n{tail}\n}}\n"
    if rng.random() < .05:
        src = src.replace("}", "", 1)
    return src


def args(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"exit_run_outline.variants": args}
