"""Generators for join_tail_arm_split_repairs (tests/module_diff.py): the module's own test shapes (a union of phases, if/else arms
sharing a tail, a label the arms goto, a goto into a later arm, a chain of two ifs joined by a goto, labelled runs reached by
gotos, a nested label inside an else chain) mutated by text edits (statements added, jumps and labels moved, wrappers added,
names reused) so the families fire in most branches and decline in the rest, plus random integer-lifetime functions with
gotos and labels, and truncated sources."""
from .integer_lifetime_repairs import function, pick

UNION = '''void f(s32 i) {
  union {
    s32 *pointer;
    s32 value;
  } phase;
  phase.value = i & 7;
  if (phase.value == 1) {
    phase.pointer = g_cursor;
    g_cursor = phase.pointer + 2;
  }
}
'''

ARMS = '''void f(s32 i) {
  s32 *p;
  s32 v;
  if (i & 3) {
    p = g_cursor;
    g_cursor = p + 2;
    p[0] = 0xDE000000;
    v = 5;
  } else {
    p = g_cursor;
    g_cursor = p + 2;
    p[0] = 0xDE000000;
    v = 7;
  }
  p[1] = v;
  g_done = 1;
}
'''

LABEL = '''void f(s32 i) {
  s32 *p;
  s32 v;
  if (i & 3) {
    p = g_cursor;
    g_cursor = p + 2;
    v = 5;
    p[0] = 0xDE000000;
    goto join;
  }
  p = g_cursor;
  g_cursor = p + 2;
  v = 7;
  p[0] = 0xDE000000;
join:
  p[1] = v;
  g_done = 1;
}
'''

COPY = '''void f(s32 i) {
  s32 *p;
  if (i == 1) {
    goto emit;
  }
  if (i == 2) {
    g_two = 1;
  } else if (i == 4) {
    p = g_cursor;
emit:
    g_cursor = p + 2;
    p[0] = 0xDE000000;
  }
  g_done = 1;
}
'''

CHAIN = '''void f(s32 mode) {
  s32 *node;
  s32 *state;
  s32 idle;
  node = g_first;
  if (mode == 0x80) {
    node = g_second;
    state = g_state;
    idle = g_idle;
    goto emit;
  }
  if (mode == 0x81) {
    node = g_second;
    state = g_state;
    do {
      idle = g_other;
emit:
      node[4] = ((idle & -256) | state[12]) & -256 | state[7];
    } while (0);
  } else {
    node = g_second;
    state = g_state;
    node[4] = (g_idle & -256) | state[12];
  }
  g_done = 1;
}
'''

RUN = '''s32 f(s32 c) {
  u8 *b;
  b = gTable;
  g(1, b);
  if (c == 1) {
    goto first;
  }
  b = gOther;
  g(2, b);
first:
  h(b);
  if (w() == 0) {
    goto out;
  }
  k(b + 12);
  return 1;
out:
  g(3, 0);
  return 0;
}
'''

TWO_RUNS = '''s32 f(s32 c) {
  u8 *b;
  s32 n;
  b = gTable;
  g(1, b);
  if (c == 1) {
    goto first;
  }
  if (c == 2) {
    b = gOther;
    g(2, b);
    goto second;
  }
  b = gThird;
  g(4, b);
first:
  h(b);
  if (w() == 0) {
    return 5;
  }
  goto second;
second:
  k(b + 12);
  return 1;
}
'''

NESTED = '''void f(s32 s) {
  f32 dx;
  f32 dz;
  f32 a;
  s32 s3;
  s3 = 0;
  if (s == 1) {
    g_a = 1;
  } else if (s == 2) {
    dx = g_x;
    dz = g_z;
    goto L;
  } else {
    if (s == 3) {
      g_b = s3;
    } else {
      return;
    }
L:
    dx = a - g_x;
    dz = a - g_z;
    sink(dx, dz);
  }
join:
  g_done = 1;
}
'''

WRAPPED = '''void f(s32 s) {
  s32 *p;
  s32 *q;
  s32 v;
  if (s & 1) {
    s32 *p_a1;
    do {
      p = g_cursor;
      g_cursor = p + 2;
    } while (0);
    v = 5;
  } else {
    { p = g_cursor; g_cursor = p + 2; }
    v = 7;
  }
  q = p;
  q[1] = v;
  g_done = 1;
}
'''

TEMPLATES = [UNION, ARMS, LABEL, COPY, CHAIN, RUN, TWO_RUNS, NESTED, WRAPPED]
STATEMENTS = ["g_extra = 1;", "step();", "p[2] = v;", "v = v + 1;", "b = gOther;", "p = g_cursor;", "goto join;", "goto emit;",
              "return;", "g_cursor = p + 2;", "v = 3;", "n = 4;", "b = gThird;", "dx = a;", "again:", "h(b);", "i++;",
              "do { v = 1; } while (0);", "{ v = 2; }", "break;", "u8 *tmp;", "s32 later;"]
EDITS = [("  p[1] = v;\n", ""), ("  g_done = 1;", "  g_done = v;"), ("  g_done = 1;", "  g_done = *p;"),
         ("    goto join;\n", "    goto join;\n    g_never = 1;\n"), ("    goto emit;\n", "    goto emit;\n    g_never = 1;\n"),
         ("  g_done = 1;", "  if (g_done) { goto emit; }\n  g_done = 1;"), ("  g_done = 1;", "  if (g_done) { goto join; }\n  g_done = 1;"),
         ("    } while (0);\n", "    } while (0);\n    g_after = 1;\n"), ("    v = 5;", "    v = 5;\n    goto out;"),
         ("    goto first;", "    goto second;"), ("  if (c == 1) {\n    goto first;\n  }\n", "  if (c == 1)\n    goto first;\n"),
         ("    goto out;", "again:\n    goto out;"), ("  k(b + 12);", "  break;"), ("  k(b + 12);", "  s32 later;\n  k(b + 12);"),
         ("  goto second;\nsecond:", "second:"), ("  h(b);", "  h(b);\n  b = gThird;\n  h(b);"),
         ("phase.value = i & 7;", "g_copy = phase;"), ("    dz = a - g_z;\n", "    dz = a - g_z;\n    g_c = 1;\n"),
         ("    return;\n", "    g_r = 1;\n"), ("  s3 = 0;\n", "  s3 = 0;\n  s3 = 1;\n"), ("L:\n", "L:\n    g_l = 1;\n"),
         ("  } else {\n    if (s == 3)", "  } else {\n    s3 = 4;\n    if (s == 3)"), ("p", "pp"), ("v", "val"), ("b", "base"),
         ("} else {", "} else if (i == 9) {\n    g_nine = 1;\n  } else {"), ("else", "else"), ("{", "{")]


def mutate(rng, src):
    for _ in range(rng.choice([0, 0, 1, 1, 2, 3])):
        r = rng.random()
        if r < .55:
            old, new = rng.choice(EDITS)
            src = src.replace(old, new, 1)
        else:
            lines = src.split("\n")
            at = rng.randint(1, max(1, len(lines) - 2))
            lines.insert(at, "  " + rng.choice(STATEMENTS))
            src = "\n".join(lines)
    if rng.random() < .03:
        src = src[:rng.randint(0, len(src))]
    elif rng.random() < .02:
        src = src.replace("}", "", 1)
    return src


def args(rng):
    if rng.random() < .15:
        src = function(rng)
    else:
        src = mutate(rng, rng.choice(TEMPLATES))
    if rng.random() < .1:
        src = "#define K 1\n" + src if rng.random() < .5 else src.replace("f(", "g(", 1)
    return [src, "f" if rng.random() < .97 else "g"]


def one(name):
    def gen(rng):
        return args(rng)
    return gen


FUNCTIONS = {f"join_tail_arm_split_repairs.{name}": one(name) for name in
             ("variants", "rename_variants", "union_variants", "tail_variants", "copy_variants", "chain_variants",
              "run_variants", "nested_run_variants", "web_split", "_run_label_copies")}
