"""Generators for exit_guard_assignment_sink (tests/module_diff.py): assignments (or declaration initialisers) written above
early-return guards, with calls, reads, statics and address-taking that must keep them in place."""


def guard(rng, k):
    cond = rng.choice(["index >= (unsigned int) gCount", "a == 0", "b == 0", "index >= limit()", "base != 0", "x > a", "(a & 3) == 1", "a == b", "p[1] == 2"])
    ret = rng.choice(["return 0U;", "return 1;", "return *base;", "index = 0;", "return;", "return x;", "goto out;", "break;", "if (a) return 2; return 3;"])
    form = rng.random()
    if form < .6:
        return f"    if ({cond}) {{\n        {ret}\n    }}\n"
    if form < .85:
        return f"    if ({cond}) {ret}\n"
    return f"    if ({cond}) {{\n        {ret}\n    }} else {{\n        a = 1;\n    }}\n"


def args(rng):
    kinds = ["char *", "int ", "unsigned char *", "const char *", "char *const ", "static char *", "volatile int ", "s32 "]
    ty = rng.choice(kinds[:3] * 4 + kinds[3:])
    init = rng.choice(["gRows", "a + 1", "next()", "a", "*p", "p->x", "gRows + 4", "(char *) a", "a++", "b = 2", "x"])
    style = rng.random()
    decls = f"    char *base;\n    int x;\n    int y;\n"
    run = ""
    if style < .45:
        run = f"    x = {rng.choice(['a + 1', 'b', 'f()', 'a'])};\n"
        if rng.random() < .6:
            run += f"    y = {rng.choice(['b', 'x', 'a * 2', 'a + 1'])};\n"
        if rng.random() < .4:
            run += f"    base = {init};\n"
    elif style < .8:
        decls = f"    {ty}base = {init};\n    int x;\n"
        if rng.random() < .3:
            decls += f"    int other{rng.choice(['', ' = *base', ' = next()', ' = 3'])};\n"
        if rng.random() < .1:
            decls += "    int arr[4];\n"
    else:
        run = f"    base = {init};\n"
    if rng.random() < .1:
        run += "    use(&x);\n"
    guards = "".join(guard(rng, k) for k in range(rng.randint(0, 3)))
    post = rng.choice(["    return *(unsigned char *)((index * 24) + base + 12);\n", "    return x + y;\n", "    return base;\n"])
    params = rng.choice(["unsigned int index, int a, int b, char *p", "unsigned int index, int a, int b, volatile char *p", "unsigned int index, int a, int b, char *p, int base"])
    head = rng.choice(["extern unsigned int gCount;\nextern char gRows[];\n\n", ""])
    src = f"{head}unsigned char pick({params}) {{\n{decls}\n{run}{guards}{post}}}\n"
    if rng.random() < .05:
        src = src.replace("    int x;\n", "    static int x;\n", 1)
    if rng.random() < .2:
        src = src.rstrip("\n")
    return [src, rng.choice(["pick"] * 40 + ["z"])]


FUNCTIONS = {"exit_guard_assignment_sink.variants": args}
