"""Generators for loop_address_argument_local (tests/module_diff.py): do-loops (and for/while walks around them) whose calls
pass `&spXX` arrays, with pointer locals set before the loop."""
from . import common

ARRAYS = ["sp168", "sp158", "spD0", "sp3C"]
CALLEES = ["func_80001000", "func_80002000", "g"]


def call(rng, arrays, siblings):
    arr = rng.choice(arrays)
    args = [rng.choice(["a", "b", "0", "p21C", "q"]), rng.choice([f"&{arr}", f"&{arr}", f"(f32 *) &{arr}", f"(&{arr})", f"&{arr}", "sp21C", "x"]),
            rng.choice(["1", f"&{rng.choice(arrays)}", "c"])]
    rng.shuffle(args)
    return f"        {rng.choice(CALLEES)}({', '.join(args[:rng.randint(2, 3)])});"


def loop(rng, arrays, indent="    "):
    kind = rng.choice(["do", "do", "do"])
    body = "\n".join(call(rng, arrays, []) for _ in range(rng.randint(0, 5)))
    if rng.random() < .15:
        body += "\n        " + rng.choice(["lab:", "goto lab;", "{ x = 1; }", "default:"])
    return f"{indent}do {{\n{body}\n{indent}}} while (i < n);\n"


def outer_loop(rng, arrays, indent="    "):
    head = rng.choice(["for (;;) {", "while (1) {", "do {", "for (i = 0; i < n; i++) {", "while (f(a)) {", "while ((a) < (b)) {"])
    inner = loop(rng, arrays, indent + "    ")
    if rng.random() < .3:
        inner += indent + "    lab:\n" + "\n".join(call(rng, arrays, []) for _ in range(rng.randint(1, 3))) + f"\n{indent}    if (x) goto lab;\n"
    tail = "} while (1);" if head == "do {" else "}"
    return f"{indent}{head}\n{inner}{indent}{tail}\n"


def setups(rng, arrays):
    out = []
    for _ in range(rng.randint(0, 3)):
        out.append(rng.choice([f"    p{rng.randint(1, 3)} = &{rng.choice(arrays)};", f"    sp21C = &{rng.choice(arrays)};", "    q = 3;", "    a = b + 1;", "", "    x(1);"]))
    return "\n".join(out) + ("\n" if out else "")


def variants(rng):
    arrays = rng.sample(ARRAYS, rng.randint(1, 3))
    defs = ""
    decls = ""
    for a in arrays:
        if rng.random() < .4:
            defs += f"#define {a} stack_{a}[0]\n"
            decls += f"    f32 stack_{a}[3];\n"
        else:
            decls += f"    {rng.choice(['f32', 'u8', 'unsigned char', 'void'])} {a}[{rng.randint(1, 8)}];\n"
    parts = []
    for _ in range(rng.randint(1, 3)):
        parts.append(setups(rng, arrays) + rng.choice([loop, outer_loop, loop])(rng, arrays))
    body = "".join(parts)
    if rng.random() < .3:
        body = setups(rng, arrays) + "    do {\n" + outer_loop(rng, arrays, "        ") + "    } while (0);\n"
    if rng.random() < .3 and arrays:
        body = body.replace("sp21C", "sp168_arg")
    src = defs + "void func_80001000(int a) {\n" + decls + body + "}\n"
    if rng.random() < .15:
        src += common.c_text(rng, 5)
    return [src, rng.choice(["func_80001000"] * 9 + ["missing"])]


FUNCTIONS = {"loop_address_argument_local.variants": variants}
