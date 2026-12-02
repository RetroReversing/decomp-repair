"""Generators for record_init_shapes (tests/module_diff.py): record-clearing loops, call windows and staged float stores."""
from .common import mutate


def counter_source(rng):
    cnt, off = rng.choice([("n", "off")] * 6 + [("i", "o"), ("n", "n")])
    stride = rng.choice(["0xD4", "212", "0x10", "8", "0x1000000"] * 3 + ["1", "0x7fffffff"])
    bound = rng.choice(["56", "0x38", "4", "56", "56", "0"])
    step = rng.choice([f"{off} += {stride};", f"{off} = {off} + {stride};"] * 3 + [f"{off} += 0x{int(stride, 0):X};"])
    tick = rng.choice([f"{cnt} += 1;", f"{cnt}++;", f"{cnt} = {cnt} + 1;", f"{cnt} = {cnt} + 1;", f"{cnt} += 2;"])
    use = rng.choice([f"*(s32 *)(base + {off}) = 0;", f"clear(base + {off});", f"base[{off}] = 0;", f"clear(base + {off}); other({off});"])
    order = rng.choice([[use, tick, step]] * 8 + [[use, step, tick], [tick, use, step], [use, step]])
    inits = rng.choice([f"{cnt} = 0; {off} = 0;"] * 6 + [f"{off} = 0; {cnt} = 0;", f"{cnt} = 0;", f"{off} = 1; {cnt} = 0;"])
    after = rng.choice(["", "f(off);", "f(off);", "f(off); f(off);", f"h({off}, 1);", f"f({off} + 1);"]).replace("off", off)
    decl = rng.choice([f"s32 {off};", f"u32 {off};", f"int {off};"])
    if cnt == off:
        decl = ""
    src = (f"extern void f();\nvoid g(u8 *base) {{\n    s32 {cnt};\n    {decl}\n    {inits}\n    do {{\n        " + "\n        ".join(order)
           + f"\n    }} while ({cnt} < {bound});\n    {after}\n}}\n")
    src = mutate(rng, src, [(f"{off} = 0;", f"{off} = 0; {off}++;"), ("do {", "do {"), ("(s32", "(u32"), (f"{use}", f"{use} {off} = 3;"), ("extern void f();", ""),
                            ("f()", "f(1)")], rounds=(0, 0, 0, 0, 1))
    asm = rng.choice([f"addiu $a0, $a0, {int(stride, 0)}"] * 4 + [f"addiu $v0, $v0, 0x{int(stride, 0):x}", "addiu $a0, $a0, 5", "nop",
                      f"/* 10 0 0 */ addiu $a0, $a0, {int(stride, 0)}", f"addiu $a0, $a1, {int(stride, 0)}"])
    return src, asm


def window_source(rng):
    g = rng.choice(["gp", "gptr"])
    ty = rng.choice(["char *", "u8 *", "Foo*", "s32 **", "u8 *", "volatile s32 *"] if rng.random() < .3 else ["char *", "u8 *", "Foo*"])
    stmts = [f"first();"]
    for _ in range(rng.randint(1, 4)):
        stmts.append(rng.choice([f"x = *{g};", f"y = {g}[1];", f"z = {g}[2];", f"w = {g}->v;", f"z = 1;", f"x = *{g} + 1;", f"{g} = 0;", f"store({g});", f"*{g} = 3;"][:6 if rng.random() < .85 else 9]))
    stmts.append("second();")
    if rng.random() < .5:
        stmts += [rng.choice([f"w = {g}[2];", f"y = *{g};", "if (a) { third(); }", "third();"]), "fourth();"]
    return f"extern {ty}{g};\nvoid g(void) {{\n    int x, y, z, w, a;\n    " + "\n    ".join(stmts) + "\n}\n"


def float_source(rng):
    lit = rng.choice(["999.0f", "1.5f", "-2.f", "10.25f", "999.0f", "0.0f", "7.0"])
    lhs = rng.choice(["*(f32 *)(p + 4)"] * 3 + ["q->v[i * 3]", "x", "(p)->f", "*(f32 *)(p)"])
    nxt = rng.choice(["t = p + 8;", "t = p + 4;", "t = q;", "t = 4;", "u = foo(p);", "t = p + 4; u = *t;"])
    body = [f"{lhs} = {lit};", nxt, rng.choice(["i += 1;", "p += 12;"])]
    if rng.random() < .2:
        body.insert(0, f"k = {lit};")
    if rng.random() < .3:
        body.insert(0, "a = b;")
    return f"void g(u8 *p, int i) {{\n    int t, u, k, a, b;\n    do {{\n        " + "\n        ".join(body) + "\n    } while (i < 4);\n}\n"


def args(rng):
    kind = rng.choice(["c", "c", "w", "f", "mix"])
    asm = rng.choice(["", "nop"])
    if kind == "c":
        src, asm = counter_source(rng)
    elif kind == "w":
        src = window_source(rng)
    elif kind == "f":
        src = float_source(rng)
    else:
        src = window_source(rng) + float_source(rng).replace("void g(", "void h(")
    return [src, rng.choice(["g"] * 9 + ["h"]), rng.choice(["mips"] * 9 + ["arm"]), asm]


def counter_args(rng):
    src, asm = counter_source(rng)
    return [src, rng.choice(["g"] * 9 + ["h"]), rng.choice(["mips"] * 9 + ["arm"]), asm]


def window_args(rng):
    return [window_source(rng), rng.choice(["g"] * 9 + ["h"])]


def float_args(rng):
    return [float_source(rng), rng.choice(["g"] * 9 + ["h"])]


def args4(rng):
    return args(rng)


FUNCTIONS = {
    "record_init_shapes.variants": args4,
    "record_init_shapes.counter_stride_inline": counter_args,
    "record_init_shapes.call_window_global_local": window_args,
    "record_init_shapes.staged_float_constant": float_args,
}
