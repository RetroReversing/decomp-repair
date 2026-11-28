"""Generators for entry_constant_local: a run of constant assignments before a loop that compares a byte literal at least twice."""

LITS = ["0xFF", "0x80", "255", "0xfe", "200", "0X1F0", "0x7F", "65536", "0xFFFF", "300u"]


def args(rng):
    lits = [rng.choice(LITS) for _ in range(2)]
    run = "\n".join(f"    {rng.choice('abcdsx')}{i} = {rng.choice(['0', '1', '-1', '0x20', '7'])};" for i in range(rng.randint(0, 5)))
    loop = rng.choice(["while (1) {", "do {", "for (i = 0; i < n; i++) {", "for (;;) {"])
    cmps = [f"if (x {rng.choice(['!=', '==', '<'])} {rng.choice(lits)}) {{ y++; }}" for _ in range(rng.randint(0, 4))]
    inner = "\n        ".join(cmps)
    close = "}" if loop != "do {" else "} while (x != 0);"
    junk = rng.choice(["", "", "    foo();\n", "    volatile int q;\n", "    const_ff = 1;\n"])
    src = f"void f(int n) {{\n    int x, i;\n{run}\n{junk}    {loop}\n        {inner}\n    {close}\n}}\n"
    return [src, rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"entry_constant_local.variants": args}
