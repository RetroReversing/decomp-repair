"""Generators for example_lifetime_repairs (branches, loop_values, float_calls, scalar_chains, success_pointers, variants): each builds the
shape its family looks for (declarations at the head of both arms of an if/else, a `while (i < N);` latch with a later read, `(s32)(f * 2.0f)`
call arguments, `t = load; t = base + t; x = t + t;`, `r = call(); p = buf; if (r != 0) return r;`) with mutations that make it refuse."""
import random


def pick(rng, items):
    return rng.choice(items)


def branches_src(rng):
    ty = pick(rng, ["s32", "s32", "u8 *", "int", "f32"])
    arms = []
    names = pick(rng, [["a"], ["a", "b"], ["a", "b", "c"]])
    values = {"a": pick(rng, ["foo(n)", "n + 1", "0", "tab[2]"]), "b": pick(rng, ["bar", "n * 2", "(s32)n"]), "c": pick(rng, ["1", "2.0f", "n"])}
    types = {"a": ty, "b": pick(rng, ["s32", "u8 *"]), "c": pick(rng, ["s32", "f32"])}
    for k in range(2):
        decls = ""
        for v in names:
            val = values[v] if (k == 0 or rng.random() < .85) else "baz(n)"
            t = types[v] if (k == 0 or rng.random() < .9) else "u16"
            decls += f"    {t}{'' if t.endswith('*') else ' '}{v} = {val};\n"
        use = pick(rng, ["use(a);", "use(a, n);", "x = a;", "", "a++;"])
        arms.append("{\n" + decls + "    " + use + "\n}")
    prefix = pick(rng, ["", "", "s32 x;\n", "s32 x = 1;\ns32 y;\n", "use(1);\n"])
    after = pick(rng, ["", "", "use(a);\n", "x = 2;\n"])
    cond = pick(rng, ["n", "n > 2", "n == 0"])
    text = f"void f(s32 n) {{\n{prefix}if ({cond}) {arms[0]} else {arms[1]}\n{after}}}\n"
    if rng.random() < .1:
        text = text.replace("if (", "volatile s32 q;\nif (", 1)
    if rng.random() < .05:
        text = text.replace("use(1);", "goto end;\nend:", 1)
    return text


def loop_src(rng):
    ty = pick(rng, ["u8", "u16", "unsigned char", "s32"])
    bound = pick(rng, ["4", "8", "0x10"])
    latch = f"do {{\n use(i);\n i++;\n}} while (i < {bound});"
    case_body = lambda: f"i = 0;\n{latch}\ngoto done;\n"
    shape = pick(rng, ["plain", "plain", "switch", "twice", "ref"])
    tail = pick(rng, ["use(i);", "x = i;", "i = 0;", "p = &i;", "use(p->i);", "i++;"])
    if shape == "switch":
        body = f"switch (n) {{\ncase 0:\n{case_body()}case 1:\n{case_body()}default:\ni = 1;\n}}\ndone:\n{tail}\n"
        if rng.random() < .3:
            body = body.replace("goto done;", "goto done;\nuse(2);", 1)
    elif shape == "twice":
        body = f"if (n) {{\ni = 0;\n{latch}\n}} else {{\ni = 0;\n{latch.replace('use(i)', 'use2(i)')}\n}}\n{tail}\n"
    elif shape == "ref":
        body = f"i = 0;\n{latch}\n{tail}\nuse(&i);\n"
    else:
        body = f"i = 0;\n{latch}\n{tail}\n"
    return f"void f(s32 n) {{\n{ty} i;\ns32 x;\ns32 *p;\n{body}}}\n"


def float_src(rng):
    params = pick(rng, ["f32 a, f32 b", "float a, float b, s32 n", "f32 a"])
    decls = pick(rng, ["", "f32 c;\n", "f32 c;\nf32 d;\n", "float c;\ns32 k;\n"])
    pre = pick(rng, ["", "c = a;\n", "c = -a;\nd = c;\n", "c = b;\n"]) if "c" in decls else ""
    args = [pick(rng, ["(s32)(a * 2.0f)", "(int)(b + 1.0f)", "(u32)(a)", "(s32)(c * 3.0f)", "(s32)(a * 2)", "n", "(s32)(foo(a))", "(s32)(d - 1.5f)", "3", "(s32)(k)"]) for _ in range(rng.randint(2, 4))]
    call = f"{pick(rng, ['gfx', 'draw', 'f'])}({', '.join(args)});"
    inner = f"{{\n{pre}{call}\n}}" if rng.random() < .2 else f"{pre}{call}"
    after = pick(rng, ["", "use(c);\n", ""])
    return f"void f({params}) {{\n{decls}{inner}\n{after}}}\n"


def chain_src(rng):
    ty = pick(rng, ["s32", "int", "u32", "u8", "unsigned int"])
    load = pick(rng, ["tab[i]", "*p", "p[2]", "n", "foo(1)", "t + 1", "*q++"])
    base = pick(rng, ["b", "n", "t"])
    stmt = pick(rng, ["x = t + t * 2;", "x = (t << 1) + t;", "x = t;", "x = foo(t) + t;", "t2 = t * t;", "b = t + t;", "x[0] = t + t;"])
    tail = pick(rng, ["", "use(t);\n", ""])
    return f"void f(s32 *p, s32 tab[4], s32 n) {{\n{ty} t;\ns32 b;\ns32 x;\ns32 t2;\ns32 i;\nt = {load};\nt = {base} + t;\n{stmt}\n{tail}}}\n"


def success_src(rng):
    ptype = pick(rng, ["u8", "s32", "Foo"])
    decl_other = pick(rng, [f"{ptype} buf[8];", f"{ptype} *other;", f"{ptype} buf[8];"])
    other = "buf" if "buf" in decl_other else "other"
    ptr = pick(rng, ["p", "q"])
    decls = f"{ptype} *{ptr};\n{decl_other}\ns32 r;\n"
    if rng.random() < .1:
        decls = decls.replace(f"{ptype} *{ptr};", f"{ptype} {ptr};")
    ret = pick(rng, ["if (r != 0) return r;", "if (r != 0) { return r; }", "if (r != 1) return r;", "if (r != 0) return 0;"])
    rep = pick(rng, [1, 1, 2])
    body = ""
    for k in range(rep):
        body += f"r = init{k}(1, 2);\n{ptr} = {other};\n{ret}\n"
    if rng.random() < .1:
        body += f"use(&{ptr});\n"
    return f"s32 f(void) {{\n{decls}{body}return 0;\n}}\n"


def header(rng):
    return pick(rng, ["", "", "", "volatile s32 vv;\n", "typedef volatile int vi;\n", "#define a 1\n", "typedef struct Foo { int x; } Foo;\n"])


def wrap(make):
    def gen(rng):
        return [make(rng), pick(rng, ["f"] * 25 + ["nope"]), header(rng)]
    return gen


def any_src(rng):
    return pick(rng, [branches_src, loop_src, float_src, chain_src, success_src])(rng)


FUNCTIONS = {
    "example_lifetime_repairs.branches": wrap(branches_src),
    "example_lifetime_repairs.loop_values": wrap(loop_src),
    "example_lifetime_repairs.float_calls": wrap(float_src),
    "example_lifetime_repairs.scalar_chains": wrap(chain_src),
    "example_lifetime_repairs.success_pointers": wrap(success_src),
    "example_lifetime_repairs.variants": wrap(any_src),
}
