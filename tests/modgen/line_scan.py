"""Generators for line_scan (tests/module_diff.py): functions in m2c's layout (one statement per line, braces alone), packed and
trailing-brace spellings, comments and strings, and lists of body lines. Line/part arguments go through WRAPPERS."""
import random

from . import common

STMTS = ["x = 1;", "temp_v0 = f(x);", "x = f(x);", "x += 3;", "p++;", "g(x, y);", "return x;", "y = x == 2;", "z = a->b;",
         "label:", "case 1:", "default:", "break;", "s32 q;", "x = y; y = x;", "} while (0);", "if (a) { b = 1; }", "/* c { */ x = 2;",
         'puts("}{");', "# define X 1"]
HEADS = ["if (a)", "if (a == b)", "else", "do", "while (x)", "for (;;)", "switch (x)", "if (f(a, (b)))"]


def block(rng, depth, indent):
    out = []
    for _ in range(rng.randint(0, 4)):
        r = rng.random()
        if depth < 3 and r < .35:
            head = rng.choice(HEADS)
            mode = rng.random()
            if mode < .55:
                out.append(f"{indent}{head}\n{indent}{{")
            elif mode < .8:
                out.append(f"{indent}{head} {{")
            else:
                out.append(f"{indent}}} else {{" if rng.random() < .5 else f"{indent}{head}{{")
            out.extend(block(rng, depth + 1, indent + "  "))
            out.append(f"{indent}}}")
            if head == "do" and rng.random() < .8:
                out.append(f"{indent}while ({rng.choice(['x', '0', 'a < b'])});")
        else:
            out.append(indent + rng.choice(STMTS))
    return out


def function(rng):
    name = rng.choice(["f"] * 10 + ["Foo::bar"])
    decls = [f"  {rng.choice(['s32', 'u8 *', 'f32'])} {rng.choice('abxyz')}{k};" for k in range(rng.randint(0, 3))]
    body = decls + block(rng, 0, "  ")
    if rng.random() < .15:
        body = ["  " + " ".join(s.strip() for s in body)]
    nl = "\n" if rng.random() < .9 else "\r\n"
    src = f"{rng.choice(['', 'void g();' + chr(10), '#define Q 1' + chr(10)])}void {name}(s32 a) {{\n" + "\n".join(body) + "\n}\n"
    return src.replace("\n", nl) if nl != "\n" and rng.random() < .3 else src, name


def pick(rng, name):
    return name if rng.random() < .95 else "missing"


def src_name(rng):
    src, name = function(rng)
    return [src, pick(rng, name)]


def body_lines(rng):
    src, name = function(rng)
    return [[l for l in src.split("\n")[1:-2]] if rng.random() < .9 else [rng.choice(STMTS + ["{", "}", "do", "  {", "while (x);"]) for _ in range(rng.randint(0, 6))]]


def with_index(rng):
    b = body_lines(rng)[0]
    return [b, rng.randint(0, max(len(b), 1)) if rng.random() < .97 else -1]


def text_name(rng):
    t = common.c_text(rng, 14) if rng.random() < .4 else " ".join(rng.choice(["x", "y", "x = x + 1;", "f(x)", "x = 3;", "x->y", "p.x", "x == 1", "int", "return", "x_1"]) for _ in range(rng.randint(0, 5)))
    return [t, rng.choice(["x", "y", "f", "x_1", "p"])]


def words_args(rng):
    return [text_name(rng)[0]]


def with_local(rng):
    return src_name(rng) + [rng.choice(["s32 tmp;", "u8 flag;"])]


def _lines(src, name):
    from decomprepair.integer_repair_support import view
    from decomprepair import line_scan
    part = view(src, name)
    if not part:
        return NotImplemented
    return [(l.start, l.end, l.text, l.source, l.indent, l.stripped) for l in line_scan.lines(part, src)]


def _body(texts):
    from decomprepair.line_scan import Line
    return [Line(0, 0, t, t) for t in texts]


def _real(n):
    from decomprepair import line_scan
    return getattr(line_scan, n)


def _decl_end(src, name):
    from decomprepair.integer_repair_support import view
    part = view(src, name)
    return NotImplemented if not part else _real("declaration_end")(part)


def _with_local(src, name, decl):
    from decomprepair.integer_repair_support import view
    part = view(src, name)
    return NotImplemented if not part else _real("with_local")(src, part, decl)


def _neg(f):
    def run(texts, index):
        if index < 0:
            return NotImplemented
        if f == "block_start" and index >= len(texts):
            return NotImplemented
        return _real(f)(_body(texts), index)
    return run


WRAPPERS = {
    "line_scan.lines": _lines,
    "line_scan.block_end": _neg("block_end"),
    "line_scan.block_start": _neg("block_start"),
    "line_scan.block_open": _neg("block_open"),
    "line_scan.loops": lambda texts: _real("loops")(_body(texts)),
    "line_scan.declaration_end": _decl_end,
    "line_scan.with_local": _with_local,
}

FUNCTIONS = {
    "line_scan.lines": src_name,
    "line_scan.relaid": src_name,
    "line_scan.block_end": with_index,
    "line_scan.block_start": with_index,
    "line_scan.block_open": with_index,
    "line_scan.loops": body_lines,
    "line_scan.words": words_args,
    "line_scan.mentions": text_name,
    "line_scan.reads_first": text_name,
    "line_scan.declaration_end": src_name,
    "line_scan.with_local": with_local,
    "line_scan.layout": src_name,
    "line_scan.packed": src_name,
}
