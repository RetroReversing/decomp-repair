"""Generators for integer_constant_repairs: functions with one or more `if (..) { ... }` phases whose statements pass the literal 1
as a whole argument or store it through `p->f = 1;`, with decoys (array bounds, sizeof, conditions, macros, a goto into the phase)."""
from decomprepair import integer_constant_repairs as _m


def pick(rng, items):
    return rng.choice(items)


def use_stmt(rng):
    r = rng.random()
    if r < .45:
        return pick(rng, ["call(1);", "use(1);", "work(x, 1);", "mix(1, 2);", "put(a, 1, b);", "call( 1 );", "use(x ,1);"])
    if r < .6:
        return pick(rng, ["p->flag = 1;", "q->on = 1;", "p -> n = 1;"])
    if r < .72:
        return pick(rng, ["x = 1;", "int t[1];", "use(t[1]);", "use(1 + x);", "use(sizeof(1));", "call(10);", "call(1.5);", "use(x1);", "if (x == 1) { y = 2; }", "x = (1);", "m(1);", "use(a.b);"])
    return pick(rng, ["x = 0;", "y = x + 2;", "step();", "n++;", "return;", "label_a:", "goto end;", "x = n;"])


def block(rng, depth):
    stmts = [use_stmt(rng) for _ in range(rng.randint(1, 4))]
    if depth < 2 and rng.random() < .35:
        stmts.insert(rng.randint(0, len(stmts)), "if (" + pick(rng, ["a", "n > 1", "x"]) + ") { " + " ".join(use_stmt(rng) for _ in range(rng.randint(1, 3))) + " }")
    return " ".join(stmts)


def args(rng):
    parts = []
    for _ in range(rng.randint(1, 3)):
        cond = pick(rng, ["mode", "a", "n > 2", "x"])
        form = rng.random()
        if form < .6:
            parts.append(f"if ({cond}) {{ {block(rng, 0)} }}")
        elif form < .8:
            parts.append(f"if ({cond}) {{ {block(rng, 0)} }} else {{ {block(rng, 1)} }}")
        elif form < .9:
            parts.append(f"if ({cond}) {use_stmt(rng)}")
        else:
            parts.append(block(rng, 1))
    body = " ".join(parts)
    if rng.random() < .08:
        body = "if (mode) goto middle; " + body.replace("{ ", "{ middle: ", 1)
    src = f"void f(int mode, int x, int n) {{ int a; {body} }}"
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    header = pick(rng, ["", "", "", "", "#define call(x) #x\n", "#define use(x) put(x)\n", "#define int long\n", "#define __repair_integer_one 5\n", "#define M 1\n", "#define __LINE__ 2\n", "#define LOG(x) x\n"])
    language = "c" if rng.random() < .94 else pick(rng, ["c++", None])
    bits = 32 if rng.random() < .94 else pick(rng, [16, None])
    return [src, "f" if rng.random() < .97 else "g", header, language, bits]


def _variants(source, name, header, language, bits):
    return _m.variants(source, name, header, language=language, int_bits=bits)


WRAPPERS = {"integer_constant_repairs.variants": _variants}
FUNCTIONS = {"integer_constant_repairs.variants": args}
