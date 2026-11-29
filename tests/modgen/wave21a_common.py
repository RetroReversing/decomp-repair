"""Shared pieces for the wave-21 batch A generators (narrow_expression_repairs ... captured_index_repairs): ANSI prototypes,
local declarations and short statements, so each module's template fires. No functions of its own."""
FUNCTIONS = {}

PROTOS = ["void show(u8 p, s32 q);", "void put(s16 p);", "s32 get(u8 p);", "void many(s32 a, s32 b, s32 c);", "void draw(char *s, s32 n);",
          "void note(s32 a);", "void tick(s32 n, s32 m);", "u32 pick(s16 a, s32 b);", "void fill(u8 *p, s32 n);", "void go(s32 n, void *q, s32 m);",
          "int take(char c);", "void out(s32 a, s32 b);"]
CALLEES = {"show": 2, "put": 1, "get": 1, "many": 3, "draw": 2, "note": 1, "tick": 2, "pick": 2, "fill": 2, "go": 3, "take": 1, "out": 2}
ARCHES = ["mips", "mips", "mips", "arm", "ppc", "x86", None]


TYPEDEFS = "typedef int s32;\ntypedef unsigned int u32;\ntypedef short s16;\ntypedef unsigned short u16;\ntypedef unsigned char u8;\ntypedef signed char s8;\n"


def header(rng, always=()):
    out = [p for p in PROTOS if rng.random() < .55 or any(p.split("(")[0].endswith(" " + a) for a in always)]
    if rng.random() < .1:
        out.append(rng.choice(["#define show(a, b) 1", "typedef int word;", "#define M 3", "volatile s32 vg;"]))
    return (TYPEDEFS if rng.random() < .93 else "") + "\n".join(out) + ("\n" if out else "")


def expr(rng, vars_, narrow=False):
    v = lambda: rng.choice(vars_)
    pool = [f"{v()} + {v()}", f"{v()} + 1", f"{v()} & 0xFF", f"{v()} * 2", f"{v()} - {v()}", f"({v()} >> 2) & 7", f"{v()} | 3", f"{v()}", "1", "0x10",
            f"{v()} << 1", f"{v()} + {v()} + 2", f"(s16)({v()} + 1)", f"- {v()}", f"{v()} ^ {v()}"]
    if rng.random() < .06:
        pool = ["*p", "g_x", "arr[1]", f"{v()} + sizeof(x)", "get(1)", f"{v()}++", "(s32)&" + v()]
    return rng.choice(pool)


def simple(rng, vars_):
    v = rng.choice(vars_)
    r = rng.random()
    if r < .6:
        return f"{v} = {expr(rng, vars_)};"
    if r < .75:
        return f"{v} += {expr(rng, vars_)};"
    if r < .85:
        return f"{v} -= 1;"
    if r < .93:
        return f"{v}++;"
    return f"{v} &= 0xFF;"


def call_stmt(rng, vars_, assigned=None):
    name = rng.choice(list(CALLEES))
    n = CALLEES[name]
    args = [rng.choice(vars_ + ["1", "0x10", "2"] if rng.random() < .8 else vars_) for _ in range(n)]
    if rng.random() < .04:
        args = args[:-1] or ["1", "2"]
    text = f"{name}({', '.join(args)});"
    if assigned and rng.random() < .5:
        return f"{assigned} = {text}"
    return text


def block(rng, vars_, depth, calls=True, lo=1, hi=3):
    out = []
    for _ in range(rng.randint(lo, hi)):
        r = rng.random()
        if depth < 2 and r < .18:
            inner = block(rng, vars_, depth + 1, calls)
            e = ""
            if rng.random() < .5:
                e = " else {\n" + block(rng, vars_, depth + 1, calls) + "\n}"
            out.append(f"if ({rng.choice(vars_)}) {{\n{inner}\n}}{e}")
        elif calls and r < .5:
            out.append(call_stmt(rng, vars_, rng.choice(vars_)))
        else:
            out.append(simple(rng, vars_))
    return "\n".join(out)


def finish(rng, src, name="h"):
    """Random framing: a trailing newline or not (`find` ends a function at its closing brace only when nothing follows)."""
    if rng.random() < .8:
        src = src.rstrip("\n")
    return src


def pick_name(rng, good="h"):
    return rng.choice([good] * 24 + ["z"])
