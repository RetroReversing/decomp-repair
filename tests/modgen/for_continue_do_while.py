"""Generators for for_continue_do_while (tests/module_diff.py): an outer `for` with `continue`s and a nested loop."""


def inner(rng):
    return rng.choice([
        "for (j = 0; j < 4; j++) { a[j] = 0; }",
        "while (k) { k--; }",
        "do { k++; } while (k < 3);",
        "if (flags & 4) {\n            for (j = 0; j < n; j++) { x += j; }\n        } else {\n            for (j = 0; j < m; j++) { y += j; }\n        }",
        "while (k) k--;",
        "for (;;) { break; }",
        "x = 1;",
    ])


def loop(rng):
    ind = rng.choice(["    ", "    ", "\t", "x "])
    head = rng.choice([
        "obj = first; obj != NULL; obj = obj->next", "i = 0; i < n; i++", "; i < n; i++", "i = 0; i < f(n); i++",
        "i = 0; ; i++", "i = 0; i < n", "p = q; p; p = p->next", "i = 0; i < n; next_i++",
    ])
    cont = rng.choice(["continue;", "if (z) continue;", "if (z) { continue; }", "continue ;"])
    nested_cont = "while (w) { if (v) continue; w--; }"
    parts = []
    for _ in range(rng.randint(1, 4)):
        parts.append(rng.choice([cont, inner(rng), nested_cont, "work(i);", "x++;"]))
    body = ("\n" + ind + "    ").join(parts)
    closing = rng.choice([f"\n{ind}}}", f"\n{ind}}}", f" }}", f"\n{ind}    }}"])
    nobrace = rng.random() < .05
    if nobrace:
        return f"{ind}for ({head}) work(i);\n"
    return f"{ind}for ({head}) {{\n{ind}    {body}{closing}\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["a::b"])
    loops = "".join(loop(rng) for _ in range(rng.randint(1, 3)))
    src = f"void {name}(void) {{\n    s32 i, j, k;\n{loops}}}\n"
    return [src, name if rng.random() < .95 else "zz"]


FUNCTIONS = {"for_continue_do_while.variants": args}
