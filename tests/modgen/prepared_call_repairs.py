"""Generators for prepared_call_repairs.variants: `dest = f(arg);` single-argument calls to a local, and the short-lived
`{ T tmp = f(arg); p = &g; dest = tmp; }` block with a pointer between the call and the copy."""
from modgen.wave21a_common import ARCHES, finish, header, pick_name

PROTO1 = ["s32 get(u8 p);", "u32 look(s32 a);", "int take(char c);", "s32 pick1(s16 a);", "s32 ptr1(char *s);", "void *where(s32 a);", "s32 *loc(u8 *p);", "s32 two(s32 a, s32 b);"]


def src(rng):
    decl = "".join(f"  {t} {n};\n" for t, n in [("s32", "d"), ("s32", "e"), ("u32", "f"), ("s32 *", "q"), ("u8 *", "q2")] if rng.random() < .9)
    body = []
    for _ in range(rng.randint(1, 3)):
        r = rng.random()
        if r < .35:
            body.append(rng.choice(["d = get(x);", "e = look(x + 1);", "d = take(x);", "f = look(x);", "d = pick1(x);", "g = get(1);", "d = get(x, 1);", "d = get(x++);",
                                    "d = two(x, 2);", "d = get(*p);", "d = get(&x);", "d = get(f(x));"]))
        elif r < .8:
            inner = rng.choice(["s32", "s32", "u32", "int", "void", "float"])
            call = rng.choice(["get(x)", "look(x)", "get(x + 1)", "pick1(x)", "get(x)", "take(x)", "look(x)", "get(x, 1)", "ptr1(0)"])
            ptr = rng.choice(["q", "q", "q2"])
            addr = rng.choice(["&g", "&h2", "&g", "&h2", "g", "&x", "q"])
            dest = rng.choice(["d", "e", "d", "d", "f", "tmp"])
            if rng.random() < .7:
                inner, call = rng.choice([("s32", "get(x)"), ("u32", "look(x)"), ("int", "take(x)"), ("s32", "pick1(x)"), ("s32", "get(x + 1)")])
            body.append(f"{{ {inner} tmp = {call}; {ptr} = {addr}; {dest} = tmp; }}" if rng.random() < .8 else f"{{\n  {inner} tmp = {call};\n  {ptr} = {addr};\n  {dest} = tmp;\n}}")
        else:
            body.append(rng.choice(["do { d = get(x); } while (0);", "if (x) {\nd = get(1);\n}", "d = 1;", "q = &g;", "while (x) { d = get(x); }", "for (;;) { e = look(2); }"]))
    gl = rng.choice(["", "", "  s32 g;\n", "  s32 g;\n  s32 h2;\n"])
    text = f"void h(s32 x, s32 *p) {{\n{decl}{gl}" + "\n".join(body) + "\n}\n"
    r = rng.random()
    if r < .03:
        text = text.replace("{\n", "{\n  volatile s32 vv;\n", 1)
    elif r < .06:
        text = text.replace("{\n", "{\n  s32 __repair_call_argument;\n", 1)
    elif r < .08:
        text = "#define get(a) 1\n" + text
    return finish(rng, text)


def args(rng):
    h = header(rng, always=("get", "look", "take")).replace("typedef", "typedef", 1)
    extra = "\n".join(p for p in PROTO1 if rng.random() < .8) + "\n"
    if rng.random() < .1:
        extra += "volatile s32 g;\n"
    return [src(rng), pick_name(rng), h + extra, rng.choice(ARCHES)]


FUNCTIONS = {"prepared_call_repairs.variants": args}
