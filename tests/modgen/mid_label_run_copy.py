"""Generators for mid_label_run_copy: the module test's sweep function (a mid-block label whose run ends in a goto) and void functions with a
labelled tail (flat, in nested `if`/`else` blocks), edited."""
from . import common

K = common.test_constants("mid_label_run_copy")
CODE = K["CODE"]
TAIL = '''void pick(float *out, int a, int b)
{
  float v;
  if (a == 1) {
    v = 1.0f;
    goto call;
  } else if (a == 2) {
    v = 2.0f;
    goto call;
  } else {
    v = 3.0f;
  }
  call: *out = f(v);
}
'''
NESTED = '''void pick(float *out, int a, int b)
{
  float v;
  if (b) {
    if (a == 1) {
      v = 1.0f;
      goto call;
    }
    if (a == 2) {
      v = 2.0f;
      goto call;
    }
    v = 3.0f;
    call: *out = f(v);
  } else {
    *out = 0;
  }
}
'''
EDITS = [
    ("goto tail;", "goto tail2;"), ("tail: push", "tail: return 0; push"), ("tail: push", "tail: break; push"), ("hit = 1; goto next;", "hit = 1; goto walk;"), ("hit = 1; goto next;", "hit = 1; return 1;"),
    ("if (d > r) {\n      s = d - r;", "if (d > r) {\n      goto tail;\n      s = d - r;"), ("goto walk;", "goto next;"), ("next:\n", "next: ;\n"), ("push(&s);", "push(&s); inner: s = 0;"),
    ("s = r - d; out[0] += s; goto tail;", "s = r - d; out[0] += s; goto tail; goto tail;"), ("  do\n  {", "  while (1)\n  {"), ("  } while (p != 0);", "  }"),
    ("s8 sweep", "void sweep"), ("sweep", "sweep2"), ("tail:", "default:"), ("tail:", "case:"), ("tail:", "tail ::"), ("{\n  u8 hit;", "{\n  tail: ;\n  u8 hit;"),
    ("v = 3.0f;\n  }", "v = 3.0f;\n  } else {\n    v = 4.0f;\n  }"), ("goto call;", "goto call; goto call;"), ("goto call;", "return;"), ("call: *out = f(v);", "call: *out = f(v); return;"),
    ("call: *out", "call: if (b) { *out = 1; } *out"), ("call: *out = f(v);", "call: *out = f(v); goto done; done: ;"), ("void pick", "int pick"), ("void pick", "static void pick"),
    ("  } else {\n    *out = 0;\n  }", "  } else {\n    *out = 0;\n  }\n  *out = 1;"), ("  } else {\n    *out = 0;\n  }", "  } else if (a) {\n    *out = 0;\n  } else {\n    *out = 5;\n  }"),
    ("  } else {\n    *out = 0;\n  }", "  } else\n    *out = 0;"), ("    v = 3.0f;\n    call:", "    v = 3.0f;\n    break;\n    call:"), ("  if (b) {", "  while (b) {"), ("  if (b) {", "  switch (b) {"),
    ("float v;", "float v; static int w;"), ("call:", "call2:"), ("goto call;", "goto call2;"), ("{\n  float v;", "{\n#if 1\n  float v;"), ("*out = f(v);", "*out = f(v); push(out);"), ("  } else {\n    v = 3.0f;\n  }\n  call:", "  }\n  call:"),
]
BASES = [(CODE, "sweep"), (CODE, "sweep"), (TAIL, "pick"), (TAIL, "pick"), (NESTED, "pick"), (NESTED, "pick")]


def args(rng):
    base, name = rng.choice(BASES)
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .04:
        name = "missing"
    elif "sweep2" in src:
        name = "sweep2"
    return [src, name]


FUNCTIONS = {"mid_label_run_copy.variants": args}
