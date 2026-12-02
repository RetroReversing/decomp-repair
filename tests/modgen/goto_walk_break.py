"""Generators for goto_walk_break (tests/module_diff.py): m2c's guarded walk (`if (c) { L: S; if (t) { if (c) goto L; } else { F; } }`)."""


def args(rng):
    cond = rng.choice(["node->parent != 0", "node->parent", "p", "n < 4", "i++ < 3", "x = y", "a  ==  b"])
    cond2 = cond if rng.random() < .85 else rng.choice(["node->child != 0", "q"])
    test = rng.choice(["node->kind != 7", "node->kind == 7", "!ok", "ok", "g(x)", "a && b", "!(a || b)", "x < 3", "x = 4"])
    label = rng.choice(["loop_9", "L1", "again"])
    step = rng.choice(["node = node->parent;", "node = node->parent;\n        n++;", "step();", "", "if (z) { z = 0; }", "q: z = 1;"])
    leave = rng.choice(["node = node->child;\n            found = 1;", "found = 1;", "", "break;", "other: found = 2;", "g();"])
    again = f"if ({cond2}) {{\n                goto {label};\n            }}"
    if rng.random() < .1:
        again = f"if ({cond2}) {{\n                goto {label};\n            }} else {{ z = 1; }}"
    arms = [f"if ({test}) {{\n            {again}\n        }} else {{\n            {leave}\n        }}",
            f"if ({test}) {{\n            {leave}\n        }} else {{\n            {again}\n        }}"]
    inner = rng.choice(arms)
    tail = rng.choice(["", "", "", "        after();\n"])
    block = f"    if ({cond}) {{\n{label}:\n        {step}\n        {inner}\n{tail}    }}"
    pre = rng.choice(["    found = 0;\n", "", "    } else "]) if False else rng.choice(["    found = 0;\n", ""])
    extra = rng.choice(["", "", "    goto " + label + ";\n"]) if rng.random() < .1 else ""
    if rng.random() < .1:
        block = "    else " + block.lstrip()
    if rng.random() < .1:
        block = block.replace("if (", "if(", 1)
    src = f"void f(Node *node) {{\n{pre}{block}\n    use(node, found);\n{extra}}}\n"
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"goto_walk_break.variants": args}
