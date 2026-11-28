"""Generators for join_store_into_leaves (tests/module_diff.py): a braced `if`/`else` tree followed by a plain store."""


def leaf(rng):
    return rng.choice(["lives = 3;", "total = saved;", "x = y + 1;", "return 1;", "goto out;", "break;", "continue;", "s32 lives = 2;", "f(x);", "u8 *level;"])


def tree(rng, depth):
    cond = rng.choice(["fresh", "a < b", "easy", "p"])
    arms = []
    for _ in range(rng.choice([2, 2, 2, 3])):
        if depth < 2 and rng.random() < .35:
            arms.append(tree(rng, depth + 1))
        else:
            arms.append(" ".join(leaf(rng) for _ in range(rng.randint(1, 2))))
    s = f"if ({cond}) {{ {arms[0]} }}"
    for i, a in enumerate(arms[1:]):
        s += f" else if (c{i}) {{ {a} }}" if i < len(arms) - 2 else f" else {{ {a} }}"
    if rng.random() < .1:
        s = s.rsplit(" else", 1)[0]
    return s


def store(rng):
    return rng.choice(["level = 0;", "level = pick;", "*p = 1;", "level = f(1);", "level = (s32) x;", "level = (u8 *) y;", "int level = 0;",
                       "level++;", "level += 2;", "lbl: level = 0;", "level == 0;", "gv = g.x;", "total = lives;"])


def args(rng):
    name = rng.choice(["f"] * 9 + ["a::b"])
    ind = rng.choice(["    ", "  "])
    nl = rng.choice(["\n", "\n", " "])
    body = ""
    for _ in range(rng.randint(1, 2)):
        t = tree(rng, 0).replace(" else ", f"\n{ind}else ") if rng.random() < .5 else tree(rng, 0)
        gap = rng.choice(["\n", "\n", " ", "\n\n", "\n" + ind + "y = 1;\n"])
        body += f"{ind}{t}{gap}{ind}{store(rng)}{nl}{ind}if (a || b) {{ level = pick; }}\n"
    if rng.random() < .3:
        body = f"    if (outer) {{\n{body}    }}\n"
    src = f"void {name}(void) {{\n{body}}}\n"
    return [src, name if rng.random() < .95 else "zz"]


FUNCTIONS = {"join_store_into_leaves.variants": args}
