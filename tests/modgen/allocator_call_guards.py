"""Generators for allocator_call_guards: functions with a pointer local set once to the address of an ordinary object (`p = &obj;`)
or a pointer-to-array local, calls dominated or not by that write, branches/loops/gotos, escapes (`&p`, a second write, a parameter)
and headers with macros whose bodies carry the pointer or directives."""


def pick(rng, items):
    return rng.choice(items)


def stmt(rng, p, depth):
    r = rng.random()
    if depth > 2:
        r *= .5
    if r < .35:
        return f"{pick(rng, ['work', 'init', 'done', 'check'])}({pick(rng, ['n', 'n + 1', p, '1, 2', 'i', ''])});\n"
    if r < .45:
        return f"{pick(rng, ['i', 'n'])} = {pick(rng, ['i + 1', '3', 'get()'])};\n"
    if r < .5:
        return pick(rng, [f"use({p});\n", "x = work(1);\n", "return;\n", "goto out;\n", "out:\n", "LOG(1);\n"])
    if r < .56:
        return pick(rng, [f"{p} = &obj2;\n", f"{p}++;\n", f"{p} += 1;\n", f"foo(&{p});\n"]) if rng.random() < .3 else "step();\n"
    if r < .8:
        s = f"if ({pick(rng, ['n', 'i', 'n > 2'])}) {{\n" + "".join(stmt(rng, p, depth + 1) for _ in range(rng.randint(1, 3))) + "}"
        if rng.random() < .4:
            s += " else {\n" + "".join(stmt(rng, p, depth + 1) for _ in range(rng.randint(1, 2))) + "}"
        return s + "\n"
    if r < .9:
        return f"while ({pick(rng, ['n', 'i'])}) {{\n" + "".join(stmt(rng, p, depth + 1) for _ in range(rng.randint(1, 3))) + "}\n"
    return "for (i = 0; i < n; i++) {\n" + stmt(rng, p, depth + 1) + "}\n"


def function(rng):
    p = pick(rng, ["p", "ptr", "cur"])
    kind = pick(rng, ["ptr", "ptr", "ptr", "arr", "arr2"])
    obj_decl = pick(rng, ["u8 obj[16];\n", "s32 obj;\n", "Foo obj;\n", "char obj[8];\n"])
    if kind == "ptr":
        pd = pick(rng, [f"u8 *{p};\n", f"Foo *{p};\n", f"s32 *{p};\n", f"struct Foo *{p};\n", f"u8 **{p};\n"])
        init = pick(rng, [f"{p} = &obj;\n", f"{p} = &obj;\n", f"{p} = &obj;\n", f"{p} = obj;\n", f"{p} = &(obj);\n"])
    else:
        pd = pick(rng, [f"char (*{p})[16];\n", f"u8 (*{p})[4];\n", f"s8 (* {p} )[ 2 ];\n", f"char (*{p})[16];\n", f"u32 (*{p})[16];\n"])
        init = f"{p} = &obj;\n"
    decls = obj_decl + pd + "s32 i;\n" + (pick(rng, ["", "", "Foo obj2;\n"]))
    pre = "".join(stmt(rng, p, 1) for _ in range(rng.randint(0, 2)))
    body = pre + init + "".join(stmt(rng, p, 0) for _ in range(rng.randint(2, 6)))
    if rng.random() < .1:
        body += f"foo(&{p});\n"
    if rng.random() < .08:
        body += f"{p} = &obj2;\n"
    params = pick(rng, ["int n", "int n", f"int n, u8 *{p}"])
    return f"void f({params}) {{\n{decls}{body}}}\n"


HEADERS = ["", "", "", "", "", "#define LOG(x) work(x)\n", "#define LOG(x) \\\n  work(p)\n", "#define LOG(x) use(p)\n", "#define K p\n", "#define work(x) init(x)\n",
           "#define STEP #\n", "typedef volatile int vint;\n", "typedef struct Foo { volatile int a; } Foo;\n", "#define step() next(ptr)\n", "#define __repair_pointer_balance 1\n",
           "class X;\n", "Foo *get(void);\n"]


def args(rng):
    src = function(rng)
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, "f" if rng.random() < .97 else "g", pick(rng, HEADERS)]


def _declarations(source, name, header=""):
    from decomprepair import allocator_call_guards as m
    part, pointers, _ = m.context(source, name, header)
    if not part:
        return []
    return [(d["type"], d["name"], d.start(), d.end()) for d in m.declarations(part)]


def _dominators(source, name, header=""):
    from decomprepair import allocator_call_guards as m, local_flow
    part, pointers, _ = m.context(source, name, header)
    if not part:
        return []
    flow = local_flow.analyze(source, name, declarations=pointers)
    if not flow:
        return []
    return [(k, sorted(v)) for k, v in sorted(m.dominators(flow).items())]


WRAPPERS = {"allocator_call_guards.declarations": _declarations, "allocator_call_guards.dominators": _dominators}
FUNCTIONS = {"allocator_call_guards.variants": args, "allocator_call_guards.declarations": args, "allocator_call_guards.dominators": args}
