"""Generators for csource (tests/module_diff.py): C sources of m2c style with definitions, stubs, comments, `#if` blocks."""
from . import common

NAMES = ["func_80001234", "func_80001240", "foo", "bar", "Foo::bar", "Foo::Foo", "Foo::~Foo", "Outer::Foo::Foo", "D_80002000", "main", "g_init"]
SIMPLE = ["func_80001234", "func_80001240", "foo", "bar", "main", "Foo", "~Foo", "bar", "Foo::bar", "Foo::Foo", "Foo::~Foo", "Outer::Foo::~Foo", "ns::bar"]
MACROS = ["FLAG_A", "FLAG_B", "VERSION", "_WIN32", "NDEBUG", "DEBUG"]
TYPES = ["void", "s32", "static s32", "u32", "f32", "static void", "struct Foo *", "const char *", "unsigned int"]
STMTS = ["temp_v0 = D_80002000;", "sp10 = arg0 + 1;", "var_a1 = func_80001240(arg0, sp10);", "if (temp_v0 == 0) {\n        return 1;\n    }",
         "for (i = 0; i < 4; i++) {\n        D_80002000[i] = (s32) temp_v0;\n    }", "while (var_a1 != 0) {\n        var_a1 -= 1;\n    }", "return temp_v0;",
         "// a } brace in a comment {", "/* block { comment */", 's = "brace } in { string";', "c = '{';", "y = bar(x) * 2.0;", "switch (arg0) {\n    case 1:\n        break;\n    }",
         "x = (s32) (f32) arg1;", "do {\n        i++;\n    } while (i < 3);"]


def stmts(rng, n=4):
    return "\n".join("    " + rng.choice(STMTS) for _ in range(rng.randint(0, n)))


USED = []


def definition(rng, name=None):
    name = name or rng.choice(NAMES)
    USED.append(name)
    ret = rng.choice(TYPES)
    params = rng.choice(["void", "s32 arg0", "s32 arg0, f32 arg1", "", "a, b"])
    kr = "\n    s32 a;\n    s32 b;" if params == "a, b" and rng.random() < .8 else ""
    quals = rng.choice(["", "", "", " const", " throw()"])
    sep = rng.choice([" ", "\n", " ", "  "])
    attr = rng.choice(["", "", "", "__attribute__((always_inline)) ", "__declspec(noinline) "])
    brace = rng.choice([" {", "\n{", " {"])
    head = f"{ret}{sep}{attr}{name}({params}){quals}{kr}"
    return f"{head}{brace}\n{stmts(rng)}\n}}\n"


def stub(rng, name=None):
    name = (name or rng.choice(SIMPLE)).split("::")[-1]
    return rng.choice([f'INCLUDE_ASM("asm/nonmatchings/foo", {name});\n', f'#pragma GLOBAL_ASM("asm/foo/{name}.s")\n',
                       f'GLOBAL_ASM("asm/{name}.s");\n', f'INCLUDE_ASM(s32, "code", {name}, s32 a);\n', f'INCLUDE_RODATA_FN("x", {name});\n',
                       f'  INCLUDE_ASM("a/b", {name}_x);\n'])


def conditional(rng, inner):
    m = rng.choice(MACROS)
    kind = rng.choice(["#ifdef %s", "#ifndef %s", "#if defined(%s)", "#if !defined(%s)", "#if %s", "#if defined(%s) && defined(FLAG_B)",
                       "#if defined %s || 1", "#if 0", "#if 1", "#if (%s)", "#if (%s) && !(%s)"])
    kind = kind.replace("%s", m)
    mid = rng.choice(["", "", "#else\n" + inner, "#elif defined(%s)\n" % rng.choice(MACROS) + inner, "#elif 0\nint z;\n#else\nint y;\n"])
    return f"{kind}\n{inner}{mid}#endif\n"


def piece(rng):
    r = rng.random()
    if r < .30:
        return definition(rng)
    if r < .45:
        return stub(rng)
    if r < .55:
        return rng.choice(["s32 foo(s32 a);\n", "extern s32 D_80002000;\n", "u32 D_80002000[4];\n", "static s32 g_init = 0;\n", "void bar(void);\n", "typedef struct Foo { s32 a; } Foo;\n"])
    if r < .63:
        return rng.choice(["#include <stdio.h>\n", "#define MAX(a, b) \\\n    ((a) > (b) ? \\\n     (a) : (b))\n", "#define LOOP while (1) { \\\n  foo(); \\\n}\n", "#pragma once\n", "#  define X 1\n"])
    if r < .72:
        return rng.choice(["// FUNCTION: 0x1000\n", "// STUB: 0x1000\n", "// NOTE: this is a note\n", "/* a comment\n * spanning lines */\n", "// polished comment\n",
                           "// TODO: later\n// second line\n", "/** doc */\n", "\n", "// GLOBAL: X 0x2000\n"])
    if r < .82:
        return conditional(rng, definition(rng))
    if r < .88:
        return rng.choice(["extern \"C\" {\n", "}\n", "namespace ns {\n", "}\n", 'extern "C" {\n' + definition(rng) + "}\n"])
    if r < .93:
        return "void run(void) {\n    y = foo(2.0) * 2.0;\n    if (y) {\n        z = 1;\n    }\n}\n"
    return common.c_text(rng, 6) + "\n"


def source(rng):
    del USED[:]
    out = []
    for _ in range(rng.randint(0, 6)):
        if rng.random() < .35:  # a comment right above a definition (what comment_above reads)
            out.append(rng.choice(["// polished comment\n", "// FUNCTION: 0x1000\n// does a thing\n", "/* block\n * comment */\n", "// STUB: 1\n", "\n// x\n"]))
        out.append(piece(rng))
    return "".join(out)


def name_for(rng, text):
    if USED and rng.random() < .8:
        return rng.choice(USED).split("::")[-1] if rng.random() < .3 else rng.choice(USED)
    return rng.choice(SIMPLE + ["func_80001234"] * 3)


def find(rng):
    t = source(rng)
    return [t, name_for(rng, t)]


def get(rng):
    return find(rng)


def replace(rng):
    t = source(rng)
    return [t, name_for(rng, t), rng.choice(["", "\n", "void foo(void) {\n}\n", "\n\nvoid x(void) { }\n\n", "INCLUDE_ASM(\"a\", foo);"])]


def at_text(rng):
    t = source(rng)
    return [t, rng.randint(0, len(t) + 2)]


def comment_above_args(rng):
    t = source(rng)
    lines = [0] + [i + 1 for i, c in enumerate(t) if c == "\n"]
    return [t, rng.choice(lines + [len(t)])]


def span_args(rng):
    t = source(rng)
    name = name_for(rng, t)
    from decomprepair import csource
    sp = csource.find(t, name)
    if sp is None or rng.random() < .15:
        a = rng.randint(0, len(t))
        sp = (a, rng.randint(a, len(t)))
    return [t, list(sp), name]


def cond_text(rng):
    atoms = [lambda: rng.choice(MACROS), lambda: f"defined({rng.choice(MACROS)})", lambda: f"defined {rng.choice(MACROS)}", lambda: str(rng.choice([0, 1, 2, 10, "1u", "0UL", "007"])),
             lambda: f"!{rng.choice(MACROS)}", lambda: "defined", lambda: f"defined({rng.choice(MACROS)}", lambda: "A + 1", lambda: "(", lambda: ")"][:rng.choice([5, 5, 9])]
    out = []
    for i in range(rng.randint(0, 5)):
        if i:
            out.append(rng.choice([" && ", " || ", " && ", " ", " + "]))
        a = rng.choice(atoms)()
        out.append(f"({a})" if rng.random() < .15 else a)
    return "".join(out)


def undefined(rng):
    return set(rng.sample(MACROS, rng.randint(2, 6)))


def condition(rng):
    return [cond_text(rng), undefined(rng)]


def pos_args(rng):
    t = source(rng)
    return [t, rng.choice([len(t), len(t), rng.randint(0, len(t))])]


def hidden(rng):
    t = source(rng)
    starts = [i + 1 for i, c in enumerate(t) if c == "\n" and t[i + 1:i + 4] not in ("#en", "#el")]
    return [t, rng.choice(starts) if starts and rng.random() < .8 else rng.choice([len(t), rng.randint(0, len(t))]), undefined(rng)]


def code_only(rng):
    return [source(rng)]


def stub_args(rng):
    return [source(rng), rng.choice(SIMPLE).split("::")[-1]]


def is_stub(rng):
    return [rng.choice([stub(rng), definition(rng), " " + stub(rng), "  #pragma  GLOBAL_ASM(x)", common.c_text(rng, 3)])]


def structor(rng):
    parts = []
    for _ in range(rng.randint(0, 3)):
        parts.append(rng.choice([definition(rng, rng.choice(["Foo::Foo", "Foo::~Foo", "Bar::Bar", "Outer::Foo::Foo", "Foo::bar"])),
                                 stub(rng, rng.choice(["Foo", "Bar"])), "// Foo::Foo( in a comment\n", piece(rng)]))
    return ["".join(parts)]


FUNCTIONS = {"csource.find": find, "csource.get": get, "csource.replace": replace, "csource._blank": code_only, "csource._code_only": code_only,
             "csource._stub": stub_args, "csource.is_stub": is_stub, "csource.structor": structor, "csource.comment_above": comment_above_args,
             "csource.marker_above": comment_above_args, "csource.at_file_scope": at_text, "csource.opens_body": span_args,
             "csource.condition_names": pos_args, "csource._condition": condition, "csource.hidden_by": hidden, "csource.surely_compiled": hidden}
