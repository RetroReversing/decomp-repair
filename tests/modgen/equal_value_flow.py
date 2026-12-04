"""Generators for equal_value_flow: variants (functions with scalar locals copied, incremented and compared across branches, loops and
`do {} while (0)`), macros_safe (read-only and hidden-effect macros) and changed (writes to names)."""
import random

NAMES = ["a", "b", "c", "i", "n"]
TYPES = ["s32", "s32", "u8", "u32", "int", "u16", "s16", "unsigned int"]


def stmt(rng, names, depth):
    v = lambda: rng.choice(names)
    r = rng.random()
    if r < .22:
        return f"{v()} = {v()};"
    if r < .34:
        return f"{v()} = {v()} {rng.choice('+-')} 1;"
    if r < .5:
        return rng.choice([f"{v()}++;", f"++{v()};", f"{v()} += 1;", f"{v()}--;", f"{v()} -= 1;", f"{v()} = ++{v()};", f"{v()} = {v()}--;"])
    if r < .58:
        return f"use({v()}, {v()});"
    if r < .64:
        return f"{v()} = foo({v()});"
    if r < .68:
        return f"{v()} = {rng.randint(0, 5)};"
    if depth > 2 or r < .72:
        return f"{v()} = {v()};"
    body = lambda: "{\n" + "".join(stmt(rng, names, depth + 1) + "\n" for _ in range(rng.randint(1, 3))) + "}"
    if r < .82:
        s = f"if ({v()}) {body()}"
        return s + (f" else {body()}" if rng.random() < .5 else "")
    if r < .88:
        return f"while ({v()}) {body()}"
    if r < .94:
        return f"do {body()} while ({rng.choice(['0', '0', v()])});"
    return f"for (i = 0; i < 4; i++) {body()}"


def simple(rng):
    names = rng.sample(["a", "b", "c", "d"], rng.randint(2, 4))
    ty = rng.choice(["int", "int", "s32", "unsigned int", "u8"])
    decls = "".join(f"{ty} {n};\n" for n in names)
    body = "".join(f"{n} = {rng.randint(0, 3)};\n" for n in names if rng.random() < .9)
    for _ in range(rng.randint(2, 7)):
        a, b = rng.sample(names, 2)
        body += rng.choice([f"{a} = {b};", f"{a} = {b};", f"{a}++;", f"{a} += 1;", f"use({a});", f"use({b}, {a});", f"{a} = {b} + 1;", f"if ({a}) {{\n{b}++;\n}}",
                            f"while ({a}) {{\nuse({b});\n}}", f"{a} = foo({b});", f"{b}--;"]) + "\n"
    if rng.random() < .5:  # an alias set once by a plain copy and only read afterwards
        al, others = names[0], names[1:]
        body = "".join(f"{n} = {rng.randint(0, 3)};\n" for n in others) + f"{al} = {others[0]};\n"
        for _ in range(rng.randint(1, 5)):
            b = rng.choice(others)
            body += rng.choice([f"use({al});", f"use({al}, {b});", f"{b}++;", f"{b} = foo({al});", f"if ({al}) {{\nuse({al});\n}}", f"{b} = {al} + 1;"]) + "\n"
    return f"void f(void) {{\n{decls}{body}}}\n"


def src(rng):
    if rng.random() < .6:
        return simple(rng)
    names = rng.sample(NAMES, rng.randint(2, 4))
    decls = "".join(f"{rng.choice(TYPES) if rng.random() < .6 else 's32'} {n};\n" for n in names)
    if rng.random() < .15:
        decls += "s32 *p;\n"
    body = ""
    for n in names:
        if rng.random() < .8:
            body += f"{n} = {rng.randint(0, 4)};\n"
    body += "".join(stmt(rng, names, 0) + "\n" for _ in range(rng.randint(2, 7)))
    if rng.random() < .1:
        body += f"p = &{rng.choice(names)};\n"
    if rng.random() < .08:
        body += "x = (int){1};\n"
    if rng.random() < .05:
        body += "asm(\"nop\");\n"
    return f"void f(void) {{\n{decls}{body}}}\n"


def header(rng):
    return rng.choice(["", "", "", "#define V(x) (x)\n", "#define Z 1\n", "#define BUMP a++\n", "#define M2C_FIELD(a, b, c) (*(c *)((u8 *)(a) + (b)))\n",
                       "typedef signed short s16;\ntypedef unsigned char u8;\ntypedef int s32;\ntypedef unsigned int u32;\ntypedef unsigned short u16;\n",
                       "typedef struct S { int x; } s32;\n", "#define int long\n"])


def variants_args(rng):
    s = src(rng)
    if rng.random() < .15:
        s = s.replace("use(", rng.choice(["V(", "Z + use(", "BUMP + use("]), 1)
    h = header(rng)
    return [s, rng.choice(["f"] * 25 + ["nope"]), h]


def macros_args(rng):
    macros = ["V", "W", "Z", "K", "M2C_FIELD", "BUMP", "G"]
    defs = rng.sample([
        "#define V(x) (x)", "#define W(x, y) ((x) + (y))", "#define Z 1", "#define K (Z + 1)", "#define BUMP a++", "#define G(x) foo(x)",
        "#define M2C_FIELD(a, b, c) ({ int q; q; })", "#define H { a = 1; }", "#define Z2 return", "#define F &a", "#define Y a + 1", "#define P(x) (x)+q"],
        rng.randint(0, 5))
    src_ = "\n".join(defs) + "\nvoid f(void) {}\n"
    hdr = "\n".join(rng.sample(defs, min(len(defs), rng.randint(0, 2))))
    body = " ".join(rng.choice(macros + ["a", "b", "x"]) + rng.choice(["", "(1)", "(a, 2)"]) for _ in range(rng.randint(0, 4)))
    return [src_, hdr, body, rng.sample(["a", "b", "q", "Z", "x"], rng.randint(0, 3))]


def changed_args(rng):
    text = rng.choice(["a = b", "a += 1", "b++", "--c", "x.a = 1", "p->a = 2", "a == b", "a <<= 2", "a = b + c", "foo(a)", "a != 1", "i = i + 1", "a>>=1", "c = a"])
    return [text, rng.sample(["a", "b", "c", "i", "p", "x"], rng.randint(0, 4))]


FUNCTIONS = {"equal_value_flow.variants": variants_args, "equal_value_flow.macros_safe": macros_args, "equal_value_flow.changed": changed_args}
