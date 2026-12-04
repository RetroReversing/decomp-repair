"""Generators for tail_return_inline (tests/module_diff.py): the module's own test source (m2c's result local at the exits) and
the two-arm closing shape from its docstring, with types, reads, jumps, tests and neighbours mutated."""
from . import common

SOURCE = '''f64 sample(f64 arg0, f64 arg1) {
    f64 value;
    f64 result;

    value = arg0 / arg1;
    result = value;
    if (arg1 > 0.0) {
        /* Duplicate return node */
        return result;
    }
    if (!(arg0 > 0.0)) {
        return value - 2.0;
    }
    result = value + 3.0;
    /* Duplicate return node */
    return result;
}
'''

TWO_ARMS = '''u8 insert(u8 *table, s32 key, s32 limit) {
    u8 result;
    u8 temp;
    s32 other;

    other = key + 1;
    if (key < limit) {
        result = %(a)s;
    } else {
        temp = table[key];
        result = %(b)s;
    }
    return result;
}
'''

EDITS = [("    use(result);\n", ""), ("    f64 result;", "    f32 result;"), ("    f64 result;", "    static f64 result;"),
         ("    f64 result;", "    f64 result, other;"), ("    result = value + 3.0;", "    if (arg1 > 1.0) {\n        result = 1.0;\n    }"),
         ("    value = arg0 / arg1;\n", "    value = arg0 / arg1;\nagain:\n    if (value > 9.0) {\n        goto again;\n    }\n"),
         ("if (arg1 > 0.0)", "if (result > 0.0)"), ("if (arg1 > 0.0)", "if (value)"), ("if (arg1 > 0.0)", "if (arg1 > 0.0 && arg0)"),
         ("if (!(arg0 > 0.0))", "if (arg0 > 0.0)"), ("if (!(arg0 > 0.0))", "if (!(arg0 > 0.0)) value = 1;\n    else if (arg0)"),
         ("    value = arg0 / arg1;\n", "    value = arg0 / arg1;\n    do {\n        value -= 1.0;\n    } while (value > 9.0);\n"),
         ("    return result;\n}", "    return result;\n    return value;\n}"), ("        return result;", "        return result; }\n    {"),
         ("    result = value;\n", "    result = value; use(&result);\n"), ("    result = value;\n", "    result = arg0;\n"),
         ("    result = value;\n", "    result = value;\n    result = arg1;\n"), ("    f64 value;\n", "    f64 value, tmp;\n"),
         ("        return value - 2.0;\n    }", "        return value - 2.0;\n    } else { x = 1; }"),
         ("sample(", "sample (")]
EDITS2 = [("        temp = table[key];\n", ""), ("temp & 0xFF", "temp"), ("temp & 0xFF", "temp + temp"), ("temp & 0xFF", "other & 0xFF"),
          ("    u8 temp;\n", "    s32 temp;\n"), ("    u8 result;\n", "    s32 result;\n"), ("key < limit", "!(key < limit)"), ("key < limit", "key"),
          ("key < limit", "key < limit && other"), ("    return result;", "    return result + 1;"), ("= 1;", "= result;"),
          ("    other = key + 1;\n", "    other = key + 1;\n    if (other) {\n"), ("    } else {", "    } else {\n        other = 1;"),
          ("    u8 temp;\n", "    u8 temp, temp2;\n"), ("table[key]", "table[temp]"), ("    return result;", "    return result;\n    return 0;")]


def variants(rng):
    r = rng.random()
    if r < .45:
        src, name, edits = SOURCE, "sample", EDITS
    elif r < .93:
        src = TWO_ARMS % {"a": rng.choice(["1", "0xFF", "key", "table[0]"]),
                          "b": rng.choice(["temp & 0xFF", "temp & 0xFF", "(temp + 1) & 0xFF", "temp", "other & 0xFF", "temp & 0xFF + temp"])}
        name, edits = "insert", EDITS2
    else:
        src, name, edits = common.c_text(rng, 12), "sample", EDITS
    src = common.mutate(rng, src, edits, rounds=(0, 0, 1, 1, 2, 3))
    return [src, name if rng.random() < .97 else "other"]


FUNCTIONS = {"tail_return_inline.variants": variants}
