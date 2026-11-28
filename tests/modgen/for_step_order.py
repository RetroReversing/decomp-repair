"""Generators for for_step_order.variants: `for` headers with two comma-separated steps."""
STEPS = ["i++", "++i", "i--", "p += 3", "p -= 4", "p = p + 3", "q |= 1", "j<<=2", "k >>= 1", "n = n - 1", "i += n", "p += i", "i = i + p",
         "f(x)", "i++ ", "  p += 0x10", "a[0]++", "p->n += 1", "x = y", "p += q[i]", "s += d.e", "p = p + i->n"]
INITS = ["i = 0", "", "i = 0, p = a", "int i = 0"]
CONDS = ["i < n", "", "p != end", "i < f(a, b)"]


def variants(rng):
    out = []
    for _ in range(rng.randint(1, 3)):
        if rng.random() < .8:
            steps = rng.sample(STEPS, 2)
            step = rng.choice([", ", ",", " , "]).join(steps)
            if rng.random() < .1:
                step += ", t++"
            if rng.random() < .1:
                step = "(" + steps[0] + ", " + steps[1] + ")"
            if rng.random() < .05:
                step = rng.choice(STEPS)
        else:
            step = ", ".join(rng.sample(["i++", "p += 3", "j--", "k += 2"], 2))
        head = f"{rng.choice(INITS)};{rng.choice([' ', ''])}{rng.choice(CONDS)};{rng.choice([' ', '', '  '])}{step}"
        if rng.random() < .05:
            head = head.replace(";", "", 1)
        out.append(f"    for ({head}) {{\n        x += 1;\n    }}")
        if rng.random() < .1:
            out[-1] = out[-1].replace("for (", "for(")
    body = "\n".join(out)
    if rng.random() < .1:
        body = body.replace("{\n        x", "{\n        for (i = 0; i < 2; i++, p += 3) y;\n        x", 1)
    src = f"void f(int n) {{\n{body}\n}}\nvoid g(void) {{ for (;;a++, b++) {{}} }}\n"
    return [src, rng.choice(["f"] * 9 + ["g", "h"])]


FUNCTIONS = {"for_step_order.variants": variants}
