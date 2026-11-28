"""Shared pieces of the wave-3 batch M generators: a C function around a body, and the usual noise."""
from . import common

NAME = "func_80001234"


def func(rng, body, name=NAME, pre="", post=""):
    """`body` inside a definition of `name`, with some text before and after (another function, a comment, a macro)."""
    head = rng.choice(["void %s(void) {", "s32 %s(s32 arg0) {", "void %s(s32 arg0, s32 arg1)\n{", "static void %s(void) {"]) % name
    other = rng.choice(["", "", "void other(void) {\n    x = 1;\n}\n", "/* comment { */\n", "#define FOO 1\n"])
    return pre + other + head + "\n" + body + "\n}\n" + post


def noise(rng, n=3):
    return common.c_text(rng, n)

FUNCTIONS = {}  # a helper file: module_diff.py loads every file in this folder
