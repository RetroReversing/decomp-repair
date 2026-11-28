"""Generators for float_local_safety (tests/module_diff.py)."""
from . import common

NAMES = ["x", "y", "i", "val", "f32", "p"]
TYPES = ["int", "f32", "f64", "u8", "const int", "unsigned int", "struct S", "void"]
STMTS = ["{n} = 1;", "{t} {n};", "{t} *{n};", "{t} {n} = 0;", "f32 {n};", "a.{n} = 2;", "p->{n} = {m};", "{t} {m}, {n};",
         "{t} {m}, *{n} = 0;", "{n} * {m};", "  f32   {n} ;", "foo({n});", "if ({n}) {{ {t} {m}; }}", "{n}[0] = 1;", "x = {n}.y;",
         "return {n};", "for (;;) {{ f32 {n}; }}", "{t} {m}[4], {n};", "// {t} {n};"]


def body(rng):
    lines = [rng.choice(STMTS).format(n=rng.choice(NAMES), m=rng.choice(NAMES), t=rng.choice(TYPES)) for _ in range(rng.randint(0, 6))]
    return rng.choice(["\n", "\n  ", " ", ";\n"]).join(lines)


def unshadowed(rng):
    text = "void fn() {" + rng.choice(["\n", ""]) + body(rng) + rng.choice(["\n", ""]) + "}"
    end = len(text) - 1 if rng.random() < .9 else rng.randint(0, len(text))
    names = rng.sample(NAMES, rng.randint(0, 3)) + ([""] if rng.random() < .05 else [])
    return [text, text.index("{"), end, *names]


FUNCTIONS = {"float_local_safety.unshadowed": unshadowed}
