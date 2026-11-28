"""Generators for copy_sink_after_call_repairs: `walk = buffer;` followed by a call statement, in blocks and out, with refusals."""
NAME = "func_80001234"
COPIES = ["walk = buffer;", "p = q;", "walk = NULL;", "x = x;", "a = return;", "walk = buffer;  "]
CALLS = ["fill(dest, n);", "if (n) {", "foo(a, (b));", "sizeof(x);", "bar(walk);", "baz(a, b) + 1;", "M2C_FIELD(a, u8*, 4) = 1;", "g(\n  a);",
         "fill(dest, n)\n", "fill(dest, n);\n    }", "walk2(buffer);", "w.walk(q);", "f(p);"]


def variants(rng):
    lines = []
    depth = 0
    for _ in range(rng.randint(1, 4)):
        if rng.random() < .3:
            lines.append("    {\n")
            depth += 1
        ind = rng.choice(["    ", "        ", "\t"])
        lines.append(ind + rng.choice(COPIES) + rng.choice(["\n", "\n", " // c\n"]))
        call = rng.choice(CALLS)
        lines.append(ind + call + "\n")
        if rng.random() < .5 and depth:
            lines.append("    }\n")
            depth -= 1
        if rng.random() < .3:
            lines.append(ind + rng.choice(["use(walk);", "walk = 1;", "q = p;", "p = q;"]) + "\n")
    lines.append("    }\n" * depth)
    head = rng.choice(["void %s(void) {", "s32 %s(void)\n{"]) % NAME
    return [head + "\n" + "".join(lines) + "}\n", NAME if rng.random() < .96 else "other"]


FUNCTIONS = {"copy_sink_after_call_repairs.variants": variants}
