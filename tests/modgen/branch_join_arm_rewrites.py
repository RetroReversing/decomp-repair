"""Generators for branch_join_arm_rewrites (tests/module_diff.py): the module's three shapes (condition bits set in each arm
of an if/else, a constant-assigning switch followed by plain statements, a negated if chain over one variable) with random
names, constants and statements between, plus mutations that make a family decline or raise inside its own `try`."""
from modgen.common import mutate

TESTS = """void update(Obj *o)
{
    f32 var_fv0_2;
    s32 var_condition_bit_2;
    f32 f;
    f = o->speed;
    if (f < 0.0f)
    {
        var_fv0_2 = f + 0.02f;
        var_condition_bit_2 = var_fv0_2 > 0.0f;
    }
    else
    {
        var_fv0_2 = f - 0.02f;
        var_condition_bit_2 = var_fv0_2 < 0.0f;
    }
    o->speed = var_fv0_2;
    if (var_condition_bit_2)
    {
        o->speed = 0.0f;
    }
    o->done = 1;
}
"""
TESTS_EDITS = [("if (var_condition_bit_2)", "if (!var_condition_bit_2)"), ("    o->speed = var_fv0_2;\n", "    var_fv0_2 = o->other;\n"),
               ("var_condition_bit_2 = var_fv0_2 > 0.0f;", "var_condition_bit_2 = o->limit > 0.0f;"), ("var_condition_bit_2 = var_fv0_2 < 0.0f;", "var_condition_bit_2 = o->limit < 0.0f;"),
               ("    o->speed = var_fv0_2;\n", "    o->speed = var_fv0_2;\n    o->other = 2;\n"), ("    o->done = 1;\n", ""), ("    else\n    {", "    else if (f)\n    {"),
               ("var_fv0_2 = f - 0.02f;", "other = 1;"), ("{\n        o->speed = 0.0f;\n    }", "o->speed = 0.0f;"), ("f32 f;", "f32 f;\n    s32 var_condition_bit_2;"),
               ("    f32 var_fv0_2;\n", ""), ("o->done = 1;", "o->done = var_condition_bit_2;"), ("if (f < 0.0f)", "if (f < 0.0f) {} else"), ("0.02f", "0.02f; f;"),
               ("o->speed = var_fv0_2;", "foo(o->speed);"), ("update", "other")]

CHAIN = """void paint(s32 kind, Node *n)
{
    s32 var_v1;
    switch (kind)
    {
      case 2:
        var_v1 = 0x3F3FFFFF;
        break;

      case 1:
        var_v1 = 0x3FFF3FFF;
        break;

      default:
        var_v1 = 0xFF0000FF;
        break;

    }

    n->color = var_v1;
    n->flags = (n->flags & ~0xFC) | 0x10;
    draw(n);
}
"""
CHAIN_EDITS = [("case 2:", "case 02:"), ("case 1:", "case 0x1:"), ("case 1:", "case -3:"), ("case 2:", "case 5u:"), ("    draw(n);\n", "    kind = 1;\n    draw(n);\n"), ("var_v1 = 0xFF0000FF;", "var_v1 = 1; var_v1 = 2;"),
               ("      default:\n        var_v1 = 0xFF0000FF;\n        break;\n", ""), ("      case 1:\n        var_v1 = 0x3FFF3FFF;\n        break;\n", "      case 1:\n        foo();\n        break;\n"),
               ("n->color = var_v1;", "n->color = var_v1 + 1;"), ("    draw(n);\n", "    draw(n);\n    other(n);\n    more(n);\n"), ("    n->color = var_v1;\n", "    if (n) { go(); }\n    n->color = var_v1;\n"),
               ("    s32 var_v1;\n", "    s32 var_v1;\n    s32 var_v2;\n"), ("case 1:", "case 1:\n        {"), ("kind", "kind_x"), ("      default:", "      case 7:\n        var_v1 = 7;\n        break;\n      case 8:\n        var_v1 = 8;\n        break;\n      default:")]

SWITCH = """void clamp(Obj *o, s16 mode)
{
    if (!(mode != 2))
    {
        o->a = 1;
    }
    else
      if (mode != 5)
    {
        o->b = 2;
    }
    else
    {
        o->c = 3;
    }
    done(o);
}
"""
SWITCH_EDITS = [("!(mode != 2)", "mode == 2"), ("(mode != 5)", "(mode != 2)"), ("(mode != 5)", "(mode != 02)"), ("o->a = 1;", "break;"), ("mode != 5", "other != 5"), ("done(o);", "mode = 3;"),
                ("o->b = 2;", "o->b = 2;\n        o->d = 4;"), ("if (!(mode != 2))", "if (!(mode != 0x2))"), ("else\n      if", "else\n    {\n      if")]


def pick(rng):
    k = rng.randrange(3)
    base, edits, name = [(TESTS, TESTS_EDITS, "update"), (CHAIN, CHAIN_EDITS, "paint"), (SWITCH, SWITCH_EDITS, "clamp")][k]
    return base, edits, name


def args(rng):
    base, edits, name = pick(rng)
    src = mutate(rng, base, edits, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .2:  # two of the shapes in one file, so several sites and families answer at once
        other, other_edits, other_name = pick(rng)
        src = src + "\n" + mutate(rng, other, other_edits, rounds=(0, 0, 1))
        if other_name == name:
            name = name
    if rng.random() < .08:
        src = src.replace("\n}\n", "\n", 1)
    return [src, rng.choice([name] * 15 + ["missing"])]


FUNCTIONS = {"branch_join_arm_rewrites.variants": args}
