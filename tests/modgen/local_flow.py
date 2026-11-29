"""Generators for local_flow (tests/module_diff.py): whole C functions with scalar locals, branches, loops, switches, labels
and gotos, plus a few mutations that make the parser decline (volatile, asm, address-of, unclosed text).

The Flow object is compared through a wire encoding (the WRAPPERS below build the same tuple the Rust `encode` writes)."""
import re
from decomprepair import local_flow
from decomprepair.integer_repair_support import locals_for, view

TYPES = ["s32", "s32", "u32", "s16", "u8", "int", "unsigned int", "char"]
NAMES = ["a", "b", "c", "i", "var_v0", "temp_a1", "x_1", "x_2", "n"]


def stmt(rng, names, labels, depth, in_loop, in_switch):
    v = lambda: rng.choice(names)
    r = rng.random()
    if depth > 3:
        r = r * .5
    if r < .12:
        return f"{v()} = {v()} + {rng.randint(0, 9)};"
    if r < .2:
        return f"{v()} = {rng.randint(0, 9)};"
    if r < .26:
        return f"foo({v()}, {v()});"
    if r < .3:
        return f"{v()} += {v()};"
    if r < .33:
        return f"s.{v()} = {v()};" if rng.random() < .5 else f"p->{v()} = 1;"
    if r < .36:
        return f"return {v()};" if rng.random() < .5 else "return;"
    if r < .4:
        return f"{v()} = {v()};"
    if r < .42 and in_loop:
        return rng.choice(["break;", "continue;"])
    if r < .44 and in_switch:
        return "break;"
    if r < .47 and labels:
        return f"goto {rng.choice(labels)};"
    if r < .5:
        return f"{v()}++;"
    body = lambda: "{\n" + block(rng, names, labels, depth + 1, in_loop, in_switch, rng.randint(1, 3)) + "}"
    sub = lambda loop=in_loop: body() if rng.random() < .8 else stmt(rng, names, labels, 4, loop, in_switch)
    if r < .64:
        s = f"if ({v()} {rng.choice(['==', '<', '>', '&&'])} {rng.choice([v(), '0'])}) " + sub()
        if rng.random() < .5:
            s += " else " + (sub() if rng.random() < .85 else "if (" + v() + ") " + sub())
        return s
    if r < .72:
        return f"while ({v()}) " + body().replace("{\n", "{\n", 1) if not in_loop else f"while ({v()}) {{\n" + block(rng, names, labels, depth + 1, True, in_switch, 2) + "}"
    if r < .8:
        i = v()
        return f"for ({i} = 0; {i} < {v()}; {i}++) {{\n" + block(rng, names, labels, depth + 1, True, in_switch, 2) + "}"
    if r < .86:
        return "do {\n" + block(rng, names, labels, depth + 1, True, in_switch, 2) + f"}} while ({v()});"
    if r < .94:
        arms = ""
        for k in range(rng.randint(1, 3)):
            arms += f"case {k}:\n" + block(rng, names, labels, depth + 1, in_loop, True, rng.randint(0, 2))
        if rng.random() < .6:
            arms += "default:\n" + block(rng, names, labels, depth + 1, in_loop, True, 1)
        return f"switch ({v()}) {{\n{arms}}}"
    if r < .97 and labels:
        return f"{rng.choice(labels)}:"
    return rng.choice(["s.x = 1;", "{ int q; q = 1; }", "struct T { int x; } w;", "x = y ? a : b;", "a = a;", "a = (a);"])


def block(rng, names, labels, depth, in_loop, in_switch, n):
    return "".join(stmt(rng, names, labels, depth, in_loop, in_switch) + "\n" for _ in range(n))


def function(rng):
    names = rng.sample(NAMES, rng.randint(1, 5))
    labels = [f"L{k}" for k in range(rng.randint(0, 2))]
    decls = "".join(f"{rng.choice(TYPES)} {n};\n" for n in names)
    if rng.random() < .1:
        decls = decls.replace(";\n", ";\n", 1) + f"s32 {names[0]};\n"  # a shadow: locals_for drops it
    body = block(rng, names, labels, 0, False, False, rng.randint(1, 7))
    for l in labels:
        if rng.random() < .85:
            body += f"{l}:\n" + stmt(rng, names, [], 3, False, False) + "\n"
    src = f"void func(void) {{\n{decls}{body}}}\n"
    r = rng.random()
    if r < .04:
        src = src.replace("{\n", "{\n    volatile s32 vv;\n", 1)
    elif r < .06:
        src = src.replace("foo(", "asm(", 1)
    elif r < .09:
        src = src.replace("foo(", "foo(&", 1)
    elif r < .11:
        src = "extern volatile s32 gStatus;\n" + src.replace("foo(", "foo(*(volatile s32 *)&gStatus + ", 1)
    elif r < .14 and len(src) > 10:
        k = rng.randrange(len(src))
        src = src[:k] + src[k + 1:]
    elif r < .16:
        src = src.replace("}\n", "", 1)
    elif r < .18:
        src = src.replace("goto ", "goto *", 1)
    elif r < .2:
        src = src.replace("{\n", "{\n    #define Q 1\n", 1)
    elif r < .22:
        src = src.replace("\n", " // note;\n", 2)
    return src


def sets(s):
    return sorted(s)


def encode(flow):
    return (flow.entry,
            [(n.start, n.end, sets(n.uses), sets(n.defines), sets(n.successors), sets(n.live)) for n in flow.nodes],
            [(d.start(), d.end(), d["name"]) for d in flow.locals],
            list(flow.labels.items()),
            [(i, l) for i, l in flow.gotos])


def _pick(source, picks):
    part = view(source, "func")
    if picks is None:
        return None
    decls = locals_for(part) if part else []
    return [decls[k] for k in picks if k < len(decls)]


def analyze(source, name, picks, allow):
    flow = local_flow.analyze(source, name, declarations=_pick(source, picks), allow_unrelated_volatile=allow)
    return None if flow is None else encode(flow)


def reachability(source, name):
    flow = local_flow.analyze(source, name)
    if flow is None:
        return None
    order, preds = flow.reachability()
    return (order, [(k, preds[k]) for k in order])


def dead(source, name, variable, pos):
    flow = local_flow.analyze(source, name)
    return None if flow is None else flow.dead(variable, pos)


def disjoint(source, name, i, j):
    flow = local_flow.analyze(source, name)
    if flow is None:
        return None
    if i >= len(flow.locals) or j >= len(flow.locals):
        return NotImplemented
    return local_flow.disjoint(flow, flow.locals[i], flow.locals[j])


def g_analyze(rng):
    src = function(rng)
    r = rng.random()
    picks = None if r < .6 else sorted(rng.sample(range(5), rng.randint(0, 3)))
    return [src, "func", picks, rng.random() < .5]


def g_hints(rng):
    src = function(rng)
    if rng.random() < .5:  # names that share a stem and type, so a pair can be reported
        src = re.sub(r"\b(x_1|x_2)\b", lambda m: m[0], src)
        src = src.replace("void func(void) {\n", "void func(void) {\n    s32 x_1;\n    s32 x_2;\n    s16 t_1;\n    s16 t_2;\n", 1)
        src = src.replace("a = ", "x_1 = ", 1).replace("b = ", "x_2 = ", 1).replace("foo(", "t_1 = t_2 = (s16)1; if (x_1) foo(", 1)
    return [src, "func"]


def g_dead(rng):
    src = function(rng)
    return [src, "func", rng.choice(NAMES), rng.randrange(len(src) + 5)]


def g_disjoint(rng):
    return [function(rng), "func", rng.randrange(5), rng.randrange(5)]


FUNCTIONS = {"local_flow.analyze": g_analyze, "local_flow.hints": g_hints, "local_flow.reachability": lambda r: [function(r), "func"],
             "local_flow.dead": g_dead, "local_flow.disjoint": g_disjoint}
WRAPPERS = {"local_flow.analyze": analyze, "local_flow.reachability": reachability, "local_flow.dead": dead, "local_flow.disjoint": disjoint}
