"""Generators for nested_goto_loop (tests/module_diff.py): m2c's `label: ... goto label;` loops with the gotos nested in later statements."""
from modgen.common import c_text

PIECES = [
    "hit |= touch(item);", "hit++;", "if (hit > 3) { break; }", "for (;;) { if (hit) { break; } hit++; }", "while (hit) { hit--; }",
    "do { hit++; } while (hit < 3);", "switch (hit) { case 1: break; default: hit = 2; }", "continue;", "item = node->item;",
    "int tmp;", "{ int k = 1; hit += k; }", "{ hit = 4; }", "hit = 0;", "if (r > 0.0f) { hit |= 1; } else { hit = 2; }",
]


def goto_tail(rng, label, depth):
    """A nested statement ending in `goto label;`, optionally with else arms and bare scopes."""
    g = rng.choice([f"goto {label};"] * 8 + ["goto done;", f"goto {label} ;"])
    if depth == 0:
        return g
    inner = goto_tail(rng, label, depth - 1)
    kind = rng.choice(["if", "if", "ifelse", "bare", "elseif", "while", "decl"])
    if kind == "if":
        return f"if (node != NULL) {{ {rng.choice(PIECES)} {inner} }}"
    if kind == "ifelse":
        return f"if (node == NULL) {{ {inner} }} else {{ {rng.choice(PIECES)} }}"
    if kind == "elseif":
        return f"if (hit) {{ {rng.choice(PIECES)} }} else if (node) {{ {inner} }} else {inner}"
    if kind == "bare":
        return f"{{ {rng.choice(PIECES)} {inner} }}"
    if kind == "decl":
        return f"{{ int z; z = 1; {inner} }}"
    return f"while (hit) {{ {inner} }}"


def args(rng):
    label = rng.choice(["loop_3"] * 12 + ["L", "default", "done"])
    pre = " ".join(rng.choice(PIECES) for _ in range(rng.randint(0, 2)))
    mid = " ".join(rng.choice(PIECES) for _ in range(rng.randint(0, 3)))
    tails = [goto_tail(rng, label, rng.randint(0, 3)) for _ in range(rng.choice([1, 1, 2]))]
    body = f"{pre}\n  {label}:\n  {mid}\n  " + "\n  ".join(tails) + "\n  done:\n  return hit;"
    if rng.random() < .12:
        body += f"\n  {label}:\n  hit = 1;"
    if rng.random() < .1:
        body = body.replace("goto", "// c\n goto", 1)
    wrap = rng.choice(["{\n  %s\n}", "{\n  int hit;\n  %s\n}", "{\n  { %s }\n}"])
    src = "int touch(int *);\n\nint sweep(Node *list, Node *node, float r)\n" + wrap % body + "\n"
    if rng.random() < .05:
        src = src.replace("sweep(", "Foo::sweep(", 1)
    if rng.random() < .05:
        src = "#define X 1\n" + src.replace("hit++", "X", 1)
    return [src, rng.choice(["sweep"] * 19 + ["other"])]


def head_args(rng):
    c = c_text(rng, 14) if rng.random() < .5 else "if (a) { b } else {  for (;;) \n {" + c_text(rng, 4)
    return [c, rng.randint(0, len(c))]


def enclosing_args(rng):
    c = c_text(rng, 14) + rng.choice(["{", "}"]) * rng.randint(0, 3)
    a = rng.randint(0, len(c))
    return [c, rng.randint(0, a), a]


FUNCTIONS = {"nested_goto_loop.variants": args, "nested_goto_loop._head": head_args, "nested_goto_loop._enclosing": enclosing_args}
