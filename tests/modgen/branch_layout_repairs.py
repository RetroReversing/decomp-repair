"""Generators for branch_layout_repairs (tests/module_diff.py): if/else arms that only select scalars before a call, `label: call(); return;` leaves
reached by gotos, switches with terminal cases, trailing stores after if/else, volatile selected bytes, identical arms testing an uninitialised
local, and shared scalar tails."""


def _name(rng):
    return rng.choice(["func"] * 19 + ["zz"])


def _header(rng):
    return rng.choice(["", "", "", "#define M 1\n", "#define a x\n", "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n",
                       "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset) + 1))\n", "extern u8 g1;\nextern s32 g2;\n"])


def _flat(rng):
    return rng.choice(["a = 1;", "a = 1; b = 2;", "b = c;", "a = 2;\n b = 3;", "x = y = 1;", "a == 1;", "g(1);", "return;", "a = 1; goto L;", "a = b * 4;", "q = 0;"])


def _call(rng):
    return rng.choice(["f(a, b);", "r = f(a);", "f(g(a), b);", "if (a) {}", "f(a)", "sizeof(a);", "h();", "x = h(1, (2));"])


def variants_args(rng):
    parts = []
    for _ in range(rng.randint(1, 3)):
        kind = rng.choice(["ifelse", "ifelse", "label", "label", "switch", "switch", "plain"])
        if kind == "ifelse":
            parts.append(f"if (c) {{ {_flat(rng)} }} else {{ {_flat(rng)} }}\n    {_call(rng)}")
        elif kind == "label":
            tail = rng.choice(["return;", "return 1;", "break;", "goto done;", "}\n    return;", "} else { a = 1; }\n    return;", "}\n    goto L1;"])
            parts.append(f"if (c) {{ goto L1; }}\n    if (d) {{ {_flat(rng)} goto L1; }}\n    return;\nL1:\n    {_call(rng)}\n    {tail}")
        elif kind == "switch":
            cases = []
            for k in rng.sample([0, 1, 2, 3, 4, 5], rng.randint(1, 5)):
                body = rng.choice(["a = 1;\n        break;", "return;", "f(1);\n        return 1;", "a = 2;", "goto out;", "s32 t; t = 1;\n        break;", "{ a = 1; }\n        break;",
                                   "if (a) { return; }\n        break;", ""])
                cases.append(f"    case {rng.choice(['', '-', ''])}{k}:\n        {body}")
            if rng.random() < .5:
                cases.append(f"    default:\n        {rng.choice(['break;', 'return;', 'a = 3;'])}")
            lead = rng.choice(["", "", "x = 1;\n"])
            parts.append(f"switch (n) {{\n{lead}" + "\n".join(cases) + "\n    }")
        else:
            parts.append(rng.choice(["while (a) { f(1); }", "for (;;) f(2);", "do { f(1); } while (c);", "L1: f(1);\n    goto L1;"]))
    decls = rng.choice(["", "    s32 t;\n", "    s32 t;\n    s32 t;\n", "    s32 t, u;\n"])
    src = f"void func(s32 a, s32 b, s32 c, s32 d, s32 n) {{\n{decls}    " + "\n    ".join(parts) + "\n}\n"
    return [src, _name(rng)]


def store_args(rng):
    store = rng.choice(["p->a = 1;", "p->a = q;", "p->a = p->b = q;", "p->v[2] = x;", "M2C_FIELD(p, s32 *, 8) = 4;", "M2C_FIELD(p, u8 *, 8) = 0x10;", "p->a = M;", "p->a = 3;", "p->a /* c */ = q;"])
    arm = lambda: rng.choice(["x = 1;", "x = 2; y = 3;", "g();", "return;", "s32 z; z = 1;", "for (;;) {}", "goto L;", "p->b = 1;", "y = x;"])
    src = f"void func(struct S *p, s32 q, s32 c) {{\n    s32 x, y;\n    if (c) {{ {arm()} }} else {{ {arm()} }}\n    {store}\n}}\n"
    if rng.random() < .3:
        src = f"void func(struct S *p, s32 q, s32 c) {{\n    s32 x, y;\n    if (c) {{ x = 1; }} else {{ x = 2; }}\n    {store}\n    if (q) {{ y = 1; }} else {{ y = 2; }}\n    p->b = q;\n}}\n"
    return [src, _name(rng), _header(rng)]


def selected_args(rng):
    lit = rng.choice(["1", "0x10", "255", "256", "7", "0"])
    outer = rng.choice(["a", "a != 0", "b"])
    one = rng.random() < .3
    empty = rng.random() < .3
    vol = rng.choice(["volatile s16", "volatile short", "volatile u16", "volatile int", "s16"])
    arms = f"if (b) {{ t = {lit}; }} else {{ t = {lit if rng.random() < .93 else '3'}; }}"
    body = f"if ({outer}) {{ {'if (1) { ' if one else ''}{arms} {'}' if one else ''}{' if (a == 0) { }' if empty else ''} }}"
    tail = rng.choice(["else { t = g1; }", "else if (1) { t = g1; }", "else { t = g3; }"])
    stmt = rng.choice(["g2 = t;", "g2 = t;", "g1 = t;", "g3 = t;"])
    exts = "".join(f"extern {rng.choice(['u8', 'unsigned char', 'u8', 's8'])} {g};\n" for g in ["g1", "g2", "g3"] if rng.random() < .93)
    src = f"{exts}void func(s32 a, s32 b) {{\n    {vol} t;\n    {body} {tail} {stmt}\n}}\n"
    return [src, _name(rng), _header(rng)]


def identical_args(rng):
    arm = rng.choice(["x = 1;", "g(1);", "x = 1; y = 2;", "case 1: x = 2;", "L: x = 1;", "x = 1; /* a */", "return;", "y = z;", "s32 w; w = 1;"])
    other = arm if rng.random() < .8 else "x = 2;"
    ty = rng.choice(["s32", "int", "float", "f32", "volatile int", "u8", "double"])
    use = rng.choice(["", "", "k = k;", "use(k);"])
    src = f"void func(s32 x, s32 y) {{\n    {ty} k;\n    {use}\n    if (k) {{ {arm} }} else {{ {other} }}\n}}\n"
    if rng.random() < .25:
        src = f"void func(s32 x, s32 y) {{\n    {ty} k;\n    {ty} m;\n    if (k) {{ {arm} }} else {{ {other} }}\n    if (m) {{ {arm} }} else {{ {other} }}\n}}\n"
    header = rng.choice(["", "", "#define k 1\n", "typedef volatile int V;\n", "typedef int T;\n"])
    return [src, _name(rng), header]


def scalar_args(rng):
    glob = rng.choice(["g", "g", "h"])
    tail = lambda: rng.choice(["t = u * 4;", "t = u * 4;", "t = u * 0x10;", "t = v * 4;", "g = 0;\n    t2 = 5;", "g = 0;\n    h = 5;", "g = 0;\n    u = 5;"])
    same = rng.random() < .8
    t1 = tail()
    t2 = t1 if same else tail()
    pre1 = rng.choice(["", "", "u = 1;", "k = 1;", "h = 2;"])
    pre2 = rng.choice(["", "", "v = 2;", "k = 1;", "h = 3;"])
    after = rng.choice(["", "", "t2 = 7;", "w = 4;", "g = 9;"])
    locals_ = "".join(f"    {t} {n};\n" for t, n in [("s32", "t"), ("s32", "u"), ("s32", "v"), ("s32", "t2"), ("s32", "w"), ("s32", "k")] if rng.random() < .92)
    exts = "".join(f"extern {t} {n};\n" for t, n in [("s32", "g"), ("u8", "h")] if rng.random() < .9)
    src = f"{exts}void func(s32 c) {{\n{locals_}    if (c) {{\n    {pre1}\n    {t1}\n    }} else {{\n    {pre2}\n    {t2}\n    }}\n    {after}\n}}\n"
    if rng.random() < .15:
        src = src.replace("    if (c)", "    c = 1;\n    if (c)")
    return [src, _name(rng), rng.choice(["", "", "#define t 1\n", "extern s32 g;\n", "#define M 2\n"])]


def text_args(rng):
    return [rng.choice(["a = 1; b = 2;", "return;", "a = 1; break;", "{ a = 1; } return 1;", "f(1);\n goto L;", "a = 1;\n x = 2; goto L2;", "if (a) { b = 1; }\n break;", "", "a = 1; return x; }", "return;\n"]) + rng.choice(["", " ", "\n"])]


def call_args(rng):
    text = rng.choice(["  r = f(a, (b));", "if (a) {}", "f(a);", "f((1)", "return f(1);", "  x = y = f(1);", "g(1) + 2;", "sizeof(a);", "f(a) ;", "  h();x=1;"])
    return [text, rng.choice([0, 0, 0, 2, 5, 40])]


FUNCTIONS = {"branch_layout_repairs.variants": variants_args, "branch_layout_repairs.store_tails": store_args,
             "branch_layout_repairs.selected_byte_stores": selected_args, "branch_layout_repairs.identical_uninitialized_arms": identical_args,
             "branch_layout_repairs.scalar_tails": scalar_args, "branch_layout_repairs.terminal_case": text_args,
             "branch_layout_repairs.flat_assignments": text_args, "branch_layout_repairs.call_statement": call_args}
