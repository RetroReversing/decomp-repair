"""Generators for pointer_pair_repairs: functions with pointer locals (`Foo *p; Bar *q;`) loaded once and read in the next scalar
assignments, `p = base->next; if (p != NULL) { base = p; }`, `use(get(1), x)` with a pointer-returning prototype in the header, pairs of disjoint
same-type pointers, and header macros / volatile typedefs that must refuse."""


def pick(rng, items):
    return rng.choice(items)


def header(rng):
    h = pick(rng, ["", "", "typedef struct Foo { int v; struct Foo *next; } Foo;\n", "typedef struct Foo Foo;\n"])
    if rng.random() < .6:
        h += "Foo *get(s32 n);\n"
    if rng.random() < .15:
        h += pick(rng, ["#define LOAD(p) ((p)->v)\n", "#define NEXT(p) ((p)->next)\n", "#define K 3\n", "#define BAD(p) ((p)->v = 1)\n", "#define P p\n",
                        "typedef volatile int vint;\n", "typedef struct Vol { volatile int x; } Vol;\n", "#define TWO(a, b) ((a) + (b))\n"])
    return h


def src(rng):
    ptrs = pick(rng, [["Foo *p;"], ["Foo *p;", "Foo *q;"], ["Foo *p;", "Bar *q;", "Foo *r;"], ["Foo *p;", "Foo *q;", "Foo *r;", "u8 *s;"], ["struct Foo *p;", "Foo *q;"]])
    scal = ["s32 x;", "s32 y;"] if rng.random() < .85 else ["s32 x;", "u8 y;"]
    decls = "\n".join(ptrs + scal)
    names = [d.split("*")[-1].rstrip(";") for d in ptrs]
    p = names[0]
    body = []
    kind = pick(rng, ["load", "load", "cond", "call", "reuse", "mix"])
    loads = [f"{p} = a->next;", f"{p} = *pp;", f"{p} = LOAD2(a);", f"{p} = NEXT(a);", f"{p} = a;", f"{p} = foo();"]
    if kind in ("load", "mix"):
        body.append(pick(rng, loads))
        for _ in range(rng.randint(1, 3)):
            body.append(pick(rng, [f"x = {p}->v;", f"y = {p}->v + 1;", f"x = LOAD({p});", f"y = {p}->v + x;", f"x = foo({p});", f"use({p});", f"x = {p};"]))
        body.append(pick(rng, ["", "use(x);", f"use({p});", "use(y);"]))
    if kind in ("cond", "mix"):
        base = pick(rng, ["a", "b"])
        form = pick(rng, [f"{p} = {base}->next;\nif ({p} != NULL) {{\n{base} = {p};\n}}", f"{p} = {base}->next;\nif ({p} != 0) {base} = {p};",
                          f"{p} = {base}->next;\nif ({p} != NULL) {{\n{base} = {p};\nuse(1);\n}}", f"{p} = {p}->next;\nif ({p} != NULL) {base} = {p};"])
        body.append(form)
    if kind in ("call", "mix"):
        body.append(pick(rng, ["use(get(1), x);", "use(x, get(n));", "use(get(x));", "get(3);", "use(get(1), get(2));", "TWO(get(1), 2);", "use(get(n + 1), n);", "(*fp)(get(1));"]))
    if kind == "reuse" or (kind == "mix" and len(names) > 1 and rng.random() < .5):
        q = names[1] if len(names) > 1 else p
        body += [f"{p} = a;", f"use({p});", f"{q} = b;", f"use({q});"]
        if rng.random() < .3:
            body.append(f"use({p});")
    if rng.random() < .08:
        body.append(f"use(&{p});")
    if rng.random() < .08:
        body.insert(0, "volatile s32 vv;")
    text = f"void f(Foo *a, Foo *b, Foo **pp, s32 n) {{\n{decls}\n" + "\n".join(body) + "\n}\n"
    return text


def decl_src(rng):
    names = rng.sample(["p", "q", "r", "s", "t"], rng.randint(2, 5))
    types = [pick(rng, ["Foo *", "Bar *", "u8 *", "struct Foo *", "Foo  *"]) for _ in names]
    return "void f(void) {\n" + "".join(f"{t}{n};\n" for t, n in zip(types, names)) + pick(rng, ["", "x = 1;\n", "use(p);\n"]) + "}\n"


def args(rng):
    return [src(rng), pick(rng, ["f"] * 30 + ["nope"]), header(rng)]


def orders_args(rng):
    return [decl_src(rng) if rng.random() < .6 else src(rng), "f"]


FUNCTIONS = {
    "pointer_pair_repairs.variants": args,
    "pointer_pair_repairs.inline_loads": args,
    "pointer_pair_repairs.conditional_loads": args,
    "pointer_pair_repairs.call_stages": args,
    "pointer_pair_repairs.reuse": args,
    "pointer_pair_repairs.declaration_orders": orders_args,
}
