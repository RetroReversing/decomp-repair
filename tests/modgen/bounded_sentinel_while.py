"""Generators for bounded_sentinel_while: `if (A0) { [i = 0;] do { B } while (A & (i < N)); }` as m2c writes it, with the spoilers."""
NAME = "func_80001234"


def pick(rng, good, bad, p=.88):
    return rng.choice(good) if rng.random() < p else rng.choice(bad)


def args(rng):
    counter = rng.choice(["i", "i", "var_s0"])
    n = pick(rng, ["4", "8", "0x10", "1"], ["0", "010"])
    a0, at = rng.choice([("(tab[8] ^ 0x10) == 0", f"(tab[{counter} + 8] ^ 0x10) == 0"), ("tab[8] == 0x10", f"tab[{counter} + 8] == 0x10"),
                         ("(tab[0 + 8] ^ 0x10) == 0", f"(tab[{counter} + 8] ^ 0x10) == 0")])
    if rng.random() < .1:
        at = at.replace("8", "9")
    sentinel = pick(rng, [f"({at})", f"(({at}))", at], [f"({at.replace('0x10', '0x11')})", f"foo({counter})", f"({at} = 1)"])
    bound = pick(rng, [f"({counter} < {n})", f"{counter} < {n}"], [f"({counter} <= {n})", f"(j < {n})"])
    op = pick(rng, ["&", "&&"], ["|"])
    body = pick(rng, [f"tab[{counter} + 8] = 0; {counter}++;", f"{counter}++;"], [f"tab[{counter} + 8] = 0; {counter}++; break;", f"lbl: {counter}++;"])
    explicit = rng.random() < .5
    init = pick(rng, [f"{counter} = 0;"], ["j = 0;"], .95) if explicit else ""
    pre = "" if explicit else pick(rng, [f"    {counter} = 0;\n"], ["", "    x = 1;\n"], .8)
    tail = pick(rng, [""], [" else { x = 2; }"], .93)
    src = (f"void {NAME}(void) {{\n    int {counter};\n{pre}    if ({a0}) {{\n        {init}\n"
           f"        do {{ {body} }} while ({sentinel} {op} {bound});\n    }}{tail}\n}}\n")
    return [src, rng.choice([NAME] * 15 + ["zz"])]


FUNCTIONS = {"bounded_sentinel_while.variants": args}
