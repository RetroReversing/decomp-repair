"""Generators for call_lifetime_repairs (tests/module_diff.py): an if/else that sets a local then a two-call tail, and calls staged from locals."""

TAILS = ["draw(v);", "draw(v);\n  show(1);", "show(x);\n  draw(v);\n  return;", "draw(v);\n  show(v);\n  return v;", "x = 1;\n  draw(v);", "draw(v);\n  if (c) show(1);",
         "draw(v);\n  show(1);\n  more(2);\n  last(3);\n  extra(4);", "draw(v);\n  show(1);\n  return;", "{ draw(v); }", "draw(v)"]


def tails_src(rng):
    typ = rng.choice(["s32", "s32", "u8", "float", "int"])
    arm1 = rng.choice(["v = 1;", "v = f(2);", "v = 3;\n    w = 2;", "v = 4;", "v = 6;"] * 4 + ["v = v + 1;", "x = 1;", "v == 2;"])
    arm2 = rng.choice(["v = 2;", "v = g(1);", "v = 5;", "v = 7; "] * 4 + ["v = 2"])
    cond = rng.choice(["c", "x > 1", "c == 1"])
    pre = rng.choice([""] * 8 + ["  w = 0;\n", "  v = 1;\n", "  q(v);\n"])
    tail = rng.choice([TAILS[1], TAILS[2], TAILS[3], TAILS[7]] * 4 + TAILS)
    kw = rng.choice([""] * 12 + ["  for (;;) {}\n", "  volatile s32 z;\n"])
    mid = "" if rng.random() < .95 else "  u(v);\n"
    return f"void h(s32 x, s32 c) {{\n  {typ} v;\n  s32 w;\n{kw}{pre}  if ({cond}) {{\n    {arm1}\n  }} else {{\n    {arm2}\n  }}{mid}\n  {tail}\n}}\n"


def staged_src(rng):
    decls = "  s32 a;\n  u8 b;\n  s32 *p;\n"
    stmts = []
    for _ in range(rng.randint(1, 3)):
        args = [rng.choice(["a", "b", "1", "0x10", "0x80000000", "2147483648", "7u", "p", "x", "a ", "08", "2147483647"]) for _ in range(rng.choice([1, 2, 2, 3, 5, 9]))]
        callee = rng.choice(["show", "show", "go", "if", "sizeof", "a", "M"])
        stmts.append(f"  {callee}({', '.join(args)});")
    inner = "  a = 1;\n" if rng.random() < .5 else ""
    wrap = rng.choice(["", "", "  if (x) {\n  %s\n  }", "  for (a = 0; a < show(a, 1); a++);\n"])
    body = "\n".join(stmts)
    if "%s" in wrap:
        body = wrap % body
    else:
        body = wrap + body
    extra = rng.choice(["", "", "  s32 __repair_call_arg0;\n", "  s32 y;\n"])
    return f"void h(s32 x) {{\n{decls}{extra}{inner}{body}\n}}\n"


def args(rng):
    src = rng.choice([tails_src, staged_src, tails_src, staged_src])(rng)
    if rng.random() < .05:
        src = "#define M(a, b) a\n" + src
    if rng.random() < .8:
        src = src.rstrip("\n")  # `find` ends a function at its closing brace only when nothing follows it
    header = rng.choice(["", "", "#define show(a, b) 1\n", "#define draw(a) 1\n"])
    return [src, rng.choice(["h"] * 20 + ["z"]), header]


def wrap(fn):
    def g(rng):
        return args(rng)
    return g


FUNCTIONS = {"call_lifetime_repairs.variants": args, "call_lifetime_repairs.tails": args, "call_lifetime_repairs.staged": args}
