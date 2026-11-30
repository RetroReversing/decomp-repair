"""Generators for expression_terms (tests/module_diff.py): C expressions (casts, M2C_FIELD, members, calls, chains of
associative operators, literals of every kind) and small functions (declarations, header typedefs, struct members, control
flow, labels). The module is an object model, so WRAPPERS compose it into the questions the Rust dispatch answers
(rust/src/modules/expression_terms.rs, `dispatch`): the tree of `parse`, `key`, `names`, `pure`, `chain`, `Types`, the type
of an expression, its interval, `exact_regrouping`, and the `sites` of a function."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from decomprepair import expression_terms as et  # noqa: E402
from decomprepair.csource import _blank  # noqa: E402

VARS = ["a", "b", "c", "d", "x", "p", "q", "s", "v", "f", "g_val", "arr"]
TYPEDEF_NAMES = ["s8", "u8", "s16", "u16", "s32", "u32", "f32", "u64", "s64", "Foo", "T"]
LITS = ["0", "1", "7", "0xFF", "0x7fffffff", "0x80000000", "255", "65535u", "10UL", "0x1ffffffffL", "3ll", "1.5", "2.0f", "1e3", ".5", "010", "0u", "4294967295",
        "0xffffffffffffffff", "9223372036854775807", "1u", "0x10u"]
CASTS = ["(u8)", "(s16)", "(u32)", "(s32)", "(u16)", "(s8)", "(f32)", "(int)", "(unsigned int)", "(u32 *)", "(s8 *)", "(void *)", "(struct Foo *)",
         "(unsigned char)", "(const u8 *)", "(volatile s32 *)", "(long long)", "(unsigned long long)", "(char *)", "(double)", "(T)", "(Foo *)", "(signed char)"]
BIN = ["+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", "&&", "||", "==", "<", ">=", "!=", "+", "+", "&", "|", "*"]


def expr(rng, depth=0):
    r = rng.random()
    if depth > 4 or r < .25:
        return rng.choice(VARS) if rng.random() < .6 else rng.choice(LITS)
    if r < .55:
        return f"{expr(rng, depth + 1)} {rng.choice(BIN)} {expr(rng, depth + 1)}"
    if r < .62:
        return f"({expr(rng, depth + 1)})"
    if r < .70:
        return f"{rng.choice(CASTS)}{expr(rng, depth + 1) if rng.random() < .5 else rng.choice(VARS)}"
    if r < .74:
        return f"{rng.choice(['-', '!', '~', '*', '&', '+', '++', '--'])}{rng.choice(VARS) if rng.random() < .6 else '(' + expr(rng, depth + 1) + ')'}"
    if r < .79:
        return f"{rng.choice(VARS)}[{expr(rng, depth + 1)}]"
    if r < .84:
        return f"{rng.choice(['f', 'g', 'func_80001000'])}({', '.join(expr(rng, depth + 1) for _ in range(rng.randint(0, 3)))})"
    if r < .88:
        return f"{rng.choice(VARS)}{rng.choice(['.', '->'])}{rng.choice(['x', 'y', 'field', 'next'])}"
    if r < .91:
        return f"M2C_FIELD({expr(rng, depth + 1)}, {rng.choice(['u32 *', 's16 *', 'u8 *', 'struct Foo *', 'f32 *', 'u32'])}, {rng.choice(LITS[:6] + ['0x10', 'a + 4'])})"
    if r < .93:
        return f"{expr(rng, depth + 1)} ? {expr(rng, depth + 1)} : {expr(rng, depth + 1)}"
    if r < .95:
        return f"{rng.choice(VARS)} {rng.choice(['=', '+=', '|=', '<<='])} {expr(rng, depth + 1)}"
    if r < .96:
        return f"{expr(rng, depth + 1)}, {expr(rng, depth + 1)}"
    if r < .97:
        return rng.choice(['sizeof(u32)', 'sizeof x', 'sizeof(a + b)', '"str"', "'c'", 'sizeof(', '"unterminated'])
    if r < .98:
        return f"{rng.choice(VARS)}{rng.choice(['++', '--'])}"
    return rng.choice(["", " ", "(", ")", "a b", "1 +", "@", "a $ b", "M2C_FIELD(a, u32, 4)", "M2C_FIELD(a, u32 *)", "x.", "x . 3"])


def chain_expr(rng):
    op = rng.choice(["+", "+", "*", "|", "&", "^", "-"])
    parts = [rng.choice(VARS[:6] + ["(a & 7)", "(b & 255)", "(c << 4)", "7", "0x300", "(u16)a", "p", "q", "(s16)b", "f()"]) for _ in range(rng.randint(2, 5))]
    text = parts[0]
    for part in parts[1:]:
        text = f"({text} {op} {part})" if rng.random() < .2 else f"{text} {op} {part}"
    if rng.random() < .2:
        text = f"({text})"
    return text


def span_args(rng, text):
    pad_l, pad_r = rng.choice(["", " ", "x ", "  "]), rng.choice(["", " ", ";"])
    full = pad_l + text + pad_r
    if rng.random() < .85:
        return [full, len(pad_l), len(pad_l) + len(text)]
    a = rng.randint(0, len(full))
    return [full, a, rng.randint(a, len(full) + 2)]


def args_parse(rng):
    text = expr(rng) if rng.random() < .75 else chain_expr(rng)
    return span_args(rng, text) + [rng.sample(TYPEDEF_NAMES, rng.randint(0, 4))]


def args_chain(rng):
    text = chain_expr(rng) if rng.random() < .8 else expr(rng)
    return span_args(rng, text) + [rng.sample(TYPEDEF_NAMES, rng.randint(0, 3))]


HEADERS = ["", "typedef unsigned int uint;\n", "typedef s32 myint;\ntypedef struct Foo Foo;\n", "typedef u16 half;\nextern volatile u32 hw;\n",
           "struct Foo { u8 x; s16 y; u32 field; struct Foo *next; };\nextern u8 table[8];\n", "#define MACRO 3\n#define LONG \\\n   (4 + 5)\nextern s32 g_val;\n",
           "typedef int mine;\ntypedef T *TP;\nunion U { u32 whole; u16 halves[2]; };\n", "extern f32 fglobal;\nextern const u8 *cp;\n", "typedef unsigned char uc;\nextern uc bytes[4];\n"]
DECLS = ["u32 a", "s32 b", "u16 c", "u8 d", "s16 x", "s32 *p", "u8 *q", "f32 f", "u32 s", "struct Foo *v", "unsigned char uc1", "volatile u32 vv",
         "char ch", "const u32 k", "s32 arr[4]", "u8 buf[8]", "Foo ff", "s64 big", "u64 ubig", "unsigned long long ull", "short sh", "long lg", "signed char sc",
         "float fl", "double db", "enum E en", "myint mi", "uint ui", "s32 a", "u32 *a"]


def stmt(rng, depth=0):
    r = rng.random()
    e = lambda: expr(rng, 2)
    if depth > 2 or r < .35:
        return rng.choice([f"{rng.choice(VARS)} = {e()};", f"{e()};", f"return {e()};", f"return;", "break;", "continue;", f"{rng.choice(VARS)} = {chain_expr(rng)};", f"goto L{rng.randint(1, 3)};"])
    if r < .5:
        return f"if ({e()}) {{ {stmt(rng, depth + 1)} }}" + (f" else {{ {stmt(rng, depth + 1)} }}" if rng.random() < .5 else "")
    if r < .55:
        return f"if ({e()})\n    {stmt(rng, depth + 1)}\n  else if ({e()}) {{\n    {stmt(rng, depth + 1)}\n  }}"
    if r < .62:
        return f"while ({e()}) {{ {stmt(rng, depth + 1)} }}"
    if r < .68:
        return f"for ({e()}; {e()}; {e()}) {{ {stmt(rng, depth + 1)} }}"
    if r < .72:
        return f"for (;;) {{ {stmt(rng, depth + 1)} }}"
    if r < .76:
        return f"do {{ {stmt(rng, depth + 1)} }} while ({e()});"
    if r < .8:
        return f"switch ({e()}) {{ case {rng.randint(0, 3)}: {stmt(rng, depth + 1)} break; default: {stmt(rng, depth + 1)} }}"
    if r < .85:
        return f"L{rng.randint(1, 3)}: {stmt(rng, depth + 1)}"
    if r < .93:
        d = rng.choice(DECLS)
        init = f" = {e()}" if rng.random() < .6 else ""
        extra = f", {rng.choice(['y', '*z', 'w[2]'])}{' = ' + e() if rng.random() < .5 else ''}" if rng.random() < .25 else ""
        return f"{d}{init}{extra};"
    if r < .96:
        return f"{{ {stmt(rng, depth + 1)} {stmt(rng, depth + 1)} }}"
    return rng.choice(["typedef int zz;", "int (*fp)(void);", "struct Foo { u8 m; } sv;", "struct Foo *np = 0;", "u32 a = {1, 2};", "case 3: x = 1;", "{ ;", "a = (b;"])


def function(rng):
    header = rng.choice(HEADERS)
    params = ", ".join(rng.sample(DECLS, rng.randint(0, 3))) or "void"
    locals_ = "".join(f"  {d};\n" for d in rng.sample(DECLS, rng.randint(0, 5)))
    body = "\n".join("  " + stmt(rng) for _ in range(rng.randint(1, 6)))
    pre = rng.choice(["", "", "extern u32 shared;\nstatic s16 sh2;\n", "/* c */\n", "// c\n"])
    ret = rng.choice(["void", "s32", "u8 *", "u32"])
    src = f"{pre}{ret} func({params})\n{{\n{locals_}{body}\n}}\n"
    if rng.random() < .1:
        src += f"\n{rng.choice(['s32 a;', 'u32 a;', 'extern f32 b;'])}\n"
    name = rng.choice(["func"] * 20 + ["other"])
    return src, name, header


def args_function(rng):
    src, name, header = function(rng)
    return [src, name, header]


TYPED = {"a": ["u32", "s32", "u16", "u8", "s16", "u32"], "b": ["u32", "s32", "u16", "s8", "u8"], "c": ["u32", "s32", "u16", "u8", "f32"],
         "d": ["u8", "u16", "s32"], "x": ["s16", "s32", "u32", "u16"], "p": ["s32 *", "u8 *", "u32 *"], "q": ["u8 *", "s16 *"], "s": ["u32", "u8"],
         "v": ["struct Foo *", "u32"], "f": ["f32", "u32"], "g_val": ["s32", "u32"], "arr": ["u16 *", "s32 arr[4]"]}


def typed_function(rng):
    decls = []
    for v, kinds in TYPED.items():
        k = rng.choice(kinds)
        if rng.random() < .9:
            decls.append(f"{k}{v}" if k.endswith("*") else (k if "[" in k else f"{k} {v}"))
    params = ", ".join(decls[:rng.randint(0, len(decls))]) or "void"
    locs = "".join(f"  {d};\n" for d in decls[len(decls) // 2:]) if rng.random() < .5 else ""
    # one declaration per name: keep the parameters and drop duplicate locals
    names = set(d.replace("*", " ").split()[-1].split("[")[0] for d in decls[:rng.randint(0, len(decls))])
    return f"s32 func({params})\n{{\n" + (locs if rng.random() < .0 else "") + "}\n", "func", rng.choice(HEADERS)


def expr_in_function(rng, chain_only=False):
    src, name, header = function(rng) if rng.random() < .3 else typed_function(rng)
    text = chain_expr(rng) if chain_only or rng.random() < .6 else expr(rng)
    marker = "  x = " + text + ";\n"
    # place the expression inside the function body
    i = src.find("{\n") + 2
    src = src[:i] + marker + src[i:]
    a = i + 6
    return [src, name, header, a, a + len(text)]


def args_expr(rng):
    return expr_in_function(rng)


def args_regroup(rng):
    if rng.random() < .7:
        ty = rng.choice(["u32", "s32", "u16", "s16", "u8", "f32", "u32", "s32"])
        names = ["a", "b", "c", "d", "x"]
        params = ", ".join(f"{rng.choice([ty, ty, ty, 'u16', 's32', 'u32'])} {n}" for n in names) + rng.choice(["", ", s32 *p", ", u8 *q"])
        op = rng.choice(["+", "+", "*", "*", "|", "&", "^", "-"])
        terms = [rng.choice(names + ["(a & 7)", "(b & 255)", "(c & 15)", "(d << 4)", "7", "0x300", "(u16)a", "p", "q", "(s16)b", "(x >> 2)", "1.5", "65535", "0x8000", "(a % 5)", "(b * 3)", "-4", "(c - d)"]) for _ in range(rng.randint(3, 5))]
        text = (f" {op} ").join(terms)
        if rng.random() < .3:
            text = f"({terms[0]} {op} {terms[1]}) {op} " + (f" {op} ").join(terms[2:])
        src = f"s32 func({params})\n{{\n  x = {text};\n}}\n"
        a = src.index("x = ") + 4
        return [src, "func", rng.choice(HEADERS[:3]), a, a + len(text)]
    return expr_in_function(rng, chain_only=True)


def tup(x):
    if isinstance(x, list):
        return tuple(tup(y) for y in x)
    return x


def lst(x):
    if isinstance(x, tuple):
        return [lst(y) for y in x]
    return x


def args_regroupings(rng):
    count = rng.choice([1, 3, 3, 4, 4, 5, 6, 3, 4, 5, 2, 0] if rng.random() < .1 else [3, 3, 4, 4, 5, 6])

    def shape(items):
        if len(items) == 1:
            return items[0]
        cut = rng.randint(1, len(items) - 1)
        return [shape(items[:cut]), shape(items[cut:])]
    return [count, shape(list(range(count))) if count else 0]


def args_render(rng):
    count, s = args_regroupings(rng)
    texts = [rng.choice(VARS) + rng.choice(["", "x"]) for _ in range(max(count, 1))]
    if rng.random() < .05:
        texts = texts[:-1]
    return [s, texts, rng.choice(["+", "|", "*"])]


def args_literal(rng):
    return [rng.choice(LITS[:1] * 6 + ["0X1F", "077", "0xdeadbeefUL", "0777u", "007", "0"] + [x for x in LITS if "." not in x and "e" not in x] * 2 + (["0b1", "0x", "1.5", "08"] if rng.random() < .1 else []))]


# ---- the Python side of the wire: objects composed into the values the Rust dispatch answers


def node_tree(n):
    return (n.kind, n.op, n.info, n.start, n.end, [node_tree(k) for k in n.kids])


def key_tree(n):
    n = et.bare(n)
    return (n.kind, n.op, n.info, [key_tree(k) for k in n.kids])


def _parsed(text, start, end, typenames):
    return et.parse(text, start, end, typenames)


def w_parse(text, start, end, typenames):
    n = _parsed(text, start, end, typenames)
    return None if n is None else node_tree(n)


def w_key(text, start, end, typenames):
    n = _parsed(text, start, end, typenames)
    return None if n is None else key_tree(n)


def w_names(text, start, end, typenames):
    n = _parsed(text, start, end, typenames)
    return None if n is None else sorted(et.names(n))


def w_pure(text, start, end, typenames):
    n = _parsed(text, start, end, typenames)
    return None if n is None else et.pure(n)


def w_chain(text, start, end, typenames):
    n = _parsed(text, start, end, typenames)
    if n is None:
        return None
    c = et.chain(n)
    return None if c is None else (c[0], [(o.start, o.end) for o in c[1]], lst(c[2]))


def ty_tree(t):
    return None if t is None else (t.kind, t.bits, t.signed, t.spelling, ty_tree(t.target))


def w_types_dump(source, name, header):
    t = et.Types(source, name, header)
    ent = lambda d: [(k, ty_tree(v)) for k, v in sorted(d.items())]
    return (t.ok, t.body_start, t.body_end, ent(t.table), ent(t.members), ent(t.typedefs), sorted(t.volatile), sorted(t.unknown),
            sorted(t.aggregates), sorted(t.locals))


def _typed(source, name, header, a, b):
    t = et.Types(source, name, header)
    return t, et.parse(source, a, b, t.typedefs)


def w_type_of(source, name, header, a, b):
    t, n = _typed(source, name, header, a, b)
    return None if n is None else ty_tree(t.of(n))


def w_interval(source, name, header, a, b):
    t, n = _typed(source, name, header, a, b)
    if n is None:
        return None
    r = t.interval(n)
    return None if r is None else tuple(r)


def w_exact(source, name, header, a, b):
    t, n = _typed(source, name, header, a, b)
    if n is None:
        return None
    c = et.chain(n)
    return None if c is None else et.exact_regrouping(t, c[0], c[1])


def w_sites(source, name, header):
    t = et.Types(source, name, header)
    return [(s.kind, s.start, s.end, s.statement, s.block, s.index, s.declaration, s.labeled) for s in et.sites(source, t)]


def w_regroupings(count, shape):
    return [lst(s) for s in et.regroupings(count, tup(shape))]


def w_render(shape, texts, op):
    return et.render(tup(shape), texts, op)


WRAPPERS = {
    "expression_terms.parse": w_parse, "expression_terms.key": w_key, "expression_terms.names": w_names,
    "expression_terms.pure": w_pure, "expression_terms.chain": w_chain, "expression_terms.types_dump": w_types_dump,
    "expression_terms.type_of": w_type_of, "expression_terms.interval": w_interval, "expression_terms.exact_regrouping": w_exact,
    "expression_terms.sites": w_sites, "expression_terms.regroupings": w_regroupings, "expression_terms.render": w_render,
    "expression_terms.literal_value": lambda text: et.literal_value(text),
}

FUNCTIONS = {
    "expression_terms.parse": args_parse, "expression_terms.key": args_parse, "expression_terms.names": args_parse,
    "expression_terms.pure": args_parse, "expression_terms.chain": args_chain, "expression_terms.types_dump": args_function,
    "expression_terms.type_of": args_expr, "expression_terms.interval": args_expr, "expression_terms.exact_regrouping": args_regroup,
    "expression_terms.sites": args_function, "expression_terms.regroupings": args_regroupings, "expression_terms.render": args_render,
    "expression_terms.literal_value": args_literal,
}
