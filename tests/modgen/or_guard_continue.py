"""Generators for or_guard_continue (tests/module_diff.py): loops ending in `if (A || B) {...}` and `if (A || B) { continue; }`."""
from modgen.common import c_text

ATOMS = ["a == 0", "b != 3", "x < y", "n >= 4", "p->flag == 1", "s[2] > 0x10", "f(x) == 1", "a = 1", "i++ < 3", "(a == 0)", "a", "k <= 7", "(x > 2)", "m->w[1] != 0"]
BODIES = ["x = 1;", "x = 1; y = 2;", "break;", "continue;", "goto out;", "while (a) { break; }", "switch (a) { case 1: break; }",
          "for (;;) { continue; }", "do { break; } while (0);", "", "if (q) { r = 1; }", c_text]


def body(rng):
    b = rng.choice(BODIES)
    return b(rng, 4) if callable(b) else b


def cond(rng):
    n = rng.choice([2] * 8 + [1, 3])
    return " || ".join(rng.choice(ATOMS) for _ in range(n))


def args(rng):
    ind = rng.choice(["    ", "\t", ""])
    out = ""
    for _ in range(rng.randint(1, 2)):
        head = rng.choice(["for (i = 0; i < n; i++)", "while (n--)", "for (;;)", "while (1)"])
        stmts = ""
        if rng.random() < .5:
            stmts += f"{ind}    z = z + 1;\n"
        if rng.random() < .3:
            stmts += f"{ind}    if ({cond(rng)}) {{ continue; }}\n"
        if rng.random() < .2:
            stmts += f"{ind}    if ({cond(rng)}) continue;\n"
        last = rng.choice(["guard"] * 7 + ["else", "tail", "none", "elsefirst"])
        if last == "guard":
            stmts += f"{ind}    if ({cond(rng)}) {{\n{ind}        {body(rng)}\n{ind}    }}\n"
        elif last == "else":
            stmts += f"{ind}    if (w) {{ z = 0; }} else if ({cond(rng)}) {{\n{ind}        {body(rng)}\n{ind}    }}\n"
        elif last == "tail":
            stmts += f"{ind}    if ({cond(rng)}) {{\n{ind}        {body(rng)}\n{ind}    }}\n{ind}    z = 3;\n"
        elif last == "elsefirst":
            stmts += f"{ind}    if ({cond(rng)}) {{\n{ind}        {body(rng)}\n{ind}    }} else {{ z = 2; }}\n"
        out += f"{ind}{head} {{\n{stmts}{ind}}}\n"
    src = f"void f(int n) {{\n{out}}}\n"
    if rng.random() < .1:
        src = src.replace("||", "/* c */ ||", 1)
    return [src, rng.choice(["f"] * 19 + ["g"])]


def flip_args(rng):
    return [rng.choice(ATOMS + ["", " a  <  b ", "(a == b)", c_text(rng, 4)])]


def jump_args(rng):
    return [" ".join(rng.choice(["break;", "continue;", "goto x;", "for (;;) { break; }", "while (a) { continue; }", "switch (a) { case 0: break; }",
                                 "do { break; } while (0);", "x = 1;", "{", "}", "for (i = 0; i < 3; i++) {"]) for _ in range(rng.randint(0, 4)))]


FUNCTIONS = {"or_guard_continue.variants": args, "or_guard_continue._flip": flip_args, "or_guard_continue._jumps": jump_args}
