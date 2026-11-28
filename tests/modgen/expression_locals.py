"""Generators for expression_locals (tests/module_diff.py): m2c-style functions with M2C_FIELD loads, cast loads, small
literals in arithmetic/comparisons and float field comparisons, plus the module's small helpers."""
import random

from . import common

TYPES = ["s32", "u32", "f32", "f64", "s16", "u8", "void *", "s32 *", "char *"]


def field(rng, depth=0, typ=None):
    base = rng.choice(["arg0", "temp_v0", "D_80001000", "sp10", "var_a1"]) if depth > 1 or rng.random() < .5 else field(rng, depth + 1, "void **")
    if rng.random() < .5:
        base = f"({rng.choice(['arg0', 'i'])} * {rng.choice(['0x18', '4', '8'])}) + {base}" if rng.random() < .5 else f"{base} + {rng.choice(['4', 'i'])}"
    return f"M2C_FIELD({base}, {typ or rng.choice(TYPES[:5])} *, {rng.choice(['0x6C', '4', '8', '0x10', '0'])})"


def stmt(rng):
    r = rng.random()
    v = rng.choice(["x", "y", "temp_v0", "arg0", "var_a1"])
    f = field(rng)
    if r < .15:
        return f"{v} = {f};"
    if r < .3:
        return f"func_80002000({f}, 1);"
    if r < .4:
        return f"{v} = (i * 0x68) + {f};"
    if r < .5:
        return f"{v} = {rng.choice(['D_800E41DC', 'D_800E41E0', 'g_flag'])} + {rng.choice(['arg0 * 4', f, 'k'])};"
    if r < .6:
        return f"{v} = *(s32 *)(arg0 + {rng.choice(['4', 'i * 4'])});"
    if r < .66:
        return f"{v} = *(f32 *)({rng.choice(['p + 8', 'foo(1) + 4', 'q'])});"
    if r < .78:
        return f"if ({v} {rng.choice(['<', '>', '>=', '<=', '=='])} {rng.choice(['0', '1', '4', '8', '16', '32', '3', '0x10', '2U', '64'])}) {{"
    if r < .84:
        return f"{v} = {rng.choice(['x', 'y'])} * {rng.choice(['2', '4', '8', '3', '16u', '0x20'])};"
    if r < .93:
        t = rng.choice(["f32", "f64"])
        t2 = t if rng.random() < .85 else ("f64" if t == "f32" else "f32")
        return f"if ({field(rng, 0, t)} {rng.choice(['<', '>', '<=', '>='])} {field(rng, 0, t2)}) {{"
    if r < .96:
        return f"s32 {v} = {f};"
    return common.c_text(rng, 4)


def source(rng, name="f"):
    lines = [stmt(rng) for _ in range(rng.randint(1, 5))]
    if rng.random() < .1:
        lines.insert(rng.randint(0, len(lines)), "}")
    head = "\n".join(rng.sample([f"extern {t} {n};" for t, n in [("s32", "D_800E41DC"), ("f32", "D_800E41E0"), ("u8 *", "g_flag"), ("void", "D_800E41E4"), ("M2C_UNK", "D_800E41E8"), ("unsigned int", "D_800E41EC")]], rng.randint(0, 4)))
    tail = rng.choice(["", "", "    return;", "    x = D_800E41DC;", "    D_800E41DC = 1;"])
    decls = "\n".join(f"    {t} {v};" for t, v in rng.sample([("s32", "x"), ("s32", "y"), ("f32", "k"), ("s32", "i")], rng.randint(0, 3)))
    extra = rng.choice(["", "", "", "    // volatile", "    int __repair_addr_;" if False else ""])
    text = f"{head}\nvoid {name}(s32 arg0) {{\n{decls}\n{extra}\n" + "\n".join("    " + l for l in lines) + f"\n{tail}\n}}\n"
    if rng.random() < .03:
        text += "\n#define Z 1"
    if rng.random() < .03:
        text = text.replace("}\n", "    volatile int w;\n}\n", 1)
    return text


def variants(rng):
    return [source(rng), "f"]


def close(rng):
    t = common.c_text(rng, 10)
    return [t, rng.randint(0, len(t))]


def statement_start(rng):
    t = source(rng)
    return [t, rng.randint(0, len(t) + 3)]


def sum_operands(rng):
    t = rng.choice(["a + b", "(a + b) + c", "a++ + b", "a += b", "x[i + 1] + y", "a + +b", "+a", "a+", "f(a + b) + g(c)", "a ++b"]) + common.c_text(rng, 3)
    s = rng.randint(0, len(t))
    return [t, s, rng.randint(s, len(t))]


def assigned_in(rng):
    n = rng.choice(["x", "arg0", "D_800E41DC", "g_flag"])
    t = " ".join(rng.choice([f"{n} = 1;", f"{n} += 2;", f"{n} == 3", f"a.{n} = 1;", f"p->{n} = 2;", f"{n}++;", f"--{n};", f"&{n}", f"y = {n};", f"{n} <<= 1;", f"{n}!=1", f"{n} >>= 2", "z = 1;"]) for _ in range(rng.randint(1, 3)))
    return [n, t]


WRAPPERS = {"expression_locals._assigned_in": lambda n, t: bool(__import__("decomprepair.expression_locals", fromlist=["x"])._assigned_in(n, t))}

FUNCTIONS = {
    "expression_locals._assigned_in": assigned_in,
    "expression_locals.variants": variants,
    "expression_locals.close": close,
    "expression_locals.statement_start": statement_start,
    "expression_locals.declaration_prefix": lambda rng: [rng.choice(["s32 *x = 1;", "const unsigned int y [4] = ", "x = 1;", "struct T *p =", "return a = 1", "void  * *z =", "  s32 x;", "int a = 2;"]) + common.c_text(rng, 2)],
    "expression_locals._sum_operands": sum_operands,
}
