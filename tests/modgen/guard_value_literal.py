"""Generators for guard_value_literal: `if (x == K) { ... y = x; ... }` arms where a read of the tested name becomes the number."""


def args(rng):
    name = rng.choice(["f"] * 12 + ["Foo::bar"])
    g = rng.choice(["gReady", "x", "mode", "n"])
    k = rng.choice(["1", "0", "5", "-1", "0x10", "3u", "-0x2", "7"])
    op = rng.choice(["=="] * 7 + ["!="] * 3)
    ws = rng.choice([" ", "", "  "])
    cast = rng.choice(["", "", "(s32) ", "(u8)", "(struct T *) ", "(int)"])

    def stmt():
        return rng.choice([
            f"gFull = {cast}{g};", f"y = {g};", f"y = {cast}{g};  ", f"y={g} ;", f"p->v = {g};", f"y += {g};", f"y = {g} + 1;",
            f"y == {g};", f"{g}++;" if rng.random() < .3 else "g();", f"{g} = 4;" if rng.random() < .3 else "h(1);",
            f"q = &{g};" if rng.random() < .3 else "z = 2;", f"if (find() == 5) {{ gFull = {g}; }}",
            f"w = {g};", f"y = ({g});", f"y = a{g};"])

    def arm(n):
        return "".join(f"        {stmt()}\n" for _ in range(n))
    n1, n2 = rng.randint(0, 4), rng.randint(0, 3)
    tail = ""
    if rng.random() < .5:
        tail = f" else {{\n{arm(n2)}    }}"
    elif rng.random() < .15:
        tail = f" else if ({g} {op} {k}) {{\n{arm(n2)}    }}"
    src = f"void {name}(int n) {{\n    if ({ws}{g}{ws}{op}{ws}{k}{ws}) {{\n{arm(n1)}    }}{tail}\n    return;\n}}\n"
    if rng.random() < .08:
        src = src.replace("{\n    return", "{\n    while (n) {\n    return") 
    if rng.random() < .1:
        src = f"void {name}(int n) {{\n    if (a) {{\n    if ({g} {op} {k}) {{\n{arm(n1)}    }}\n    }}\n}}\n"
    return [src, name if rng.random() < .95 else "g"]


FUNCTIONS = {"guard_value_literal.variants": args}
