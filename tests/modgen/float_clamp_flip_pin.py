"""Generators for float_clamp_flip_pin: the module test's clamp-in-a-loop function, edited (spellings of the clamp, loops, locals, several clamps)."""
from . import common

K = common.test_constants("float_clamp_flip_pin")
LOOP = K["LOOP"]
TWO = LOOP.replace("    view->alpha", "    opacity = (view->opacity > 0) ? view->opacity : 0;\n    view->alpha")
EDITS = [
    ("  do\n  {", "  {"), ("  }\n  while (i < 6);", "  }"), ("  do\n  {", "  while (i < 6)\n  {"), ("  }\n  while (i < 6);", "  }"), ("  do\n  {", "  for (i = 0; i < 6; i++)\n  {"),
    ("(view->opacity) : (0.0f)", "(view->alpha) : (0.0f)"), ("(view->opacity > 0.0f)", "(view->opacity > 0.0)"), ("(view->opacity > 0.0f)", "(view->opacity > 0)"),
    ("(view->opacity > 0.0f)", "(view->opacity >  0.f )"), ("(view->opacity) : (0.0f)", "view->opacity : 0.0f"), ("(view->opacity) : (0.0f)", "view->opacity : 1.0f"),
    ("(view->opacity > 0.0f)", "(view->opacity < 0.0f)"), ("f32 opacity;", "float opacity;"), ("f32 opacity;", "register f32 opacity;"), ("f32 opacity;", "u32 opacity;"),
    ("f32 opacity;", "f32 opacity;\n  f32 __repair_zero;"), ("f32 opacity;", "f32 other;"), ("view->opacity", "view->a[3]"), ("view->opacity", "tbl[i]"), ("view->opacity", "view .  opacity"),
    ("opacity = (view", "opacity = ((view"), ("(0.0f);", "(0.0f));"), ("void f(void)", "void g(void)"), ("    opacity", "\topacity"), ("touch(view);", "touch(view);\n    opacity = (view->opacity > 0.0f) ? (view->opacity) : (0.0f);"),
    ("  i = 0;", "  i = 0;\n  opacity = 0.0f;"), ("{\n  f32", "{\n  /* c */ f32"),
]


def args(rng):
    base = rng.choice([LOOP, LOOP, TWO])
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    name = "f" if rng.random() > .05 else "missing"
    if "void g" in src and rng.random() < .8:
        name = "g"
    return [src, name]


FUNCTIONS = {"float_clamp_flip_pin.variants": args}
