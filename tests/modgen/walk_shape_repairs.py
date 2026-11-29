"""Generators for walk_shape_repairs: the module's own test source (a block-cache walk) mutated so that each family of
rewrites (pointer inline, condition capture, value reuse, arm scratch, reassociation, handle copy, store moves, chain) fires or declines."""
from . import common

C = common.test_constants("walk_shape_repairs")
SOURCE = C["SOURCE"]
RUNS = """void put(Out *out, s32 a, s32 b, s32 *p) {
  s32 x;
  s32 y;
  s32 z;
  x = a + 1;
  y = b + 2;
  z = x;
  out->a = x;
  out->b = y;
  out->c[0] = 1;
  out->c[1] = 2;
  p[2] = a;
  p[3] = b;
  x++;
  if (a) {
    y = 3;
    z = 4;
    sink(y);
  }
  out->d = z;
}
"""
EDITS = [
    ("      log_count++;", "      log_count++;\n      sink(e);"), ("e = &log_table[log_count];", "e = &log_table[log_count + 1];"),
    ("      e->data = node->data;\n", ""), ("log_count++;", "log_count += 2;"), ("if (node->tag == key && node->addr < hi && start < node->addr) {",
     "if (node->tag == key || node->addr < hi && start < node->addr) {"), ("a0 = node->addr;\n      a1", "a0 = node->len;\n      a1"),
    ("      a1 = node->len;\n", "      a1 = node->len;\n      sink(a0);\n"), ("if (start + size >= a0 + 0x600)", "if (start + size >= a0 + 0x601)"),
    ("v = 0x600 - a1;", "v = 0x600 - a1 + v;"), ("size = size - 0x600 + v;", "size = size - 0x601 + v;"), ("start -= v - 0x600;", "start -= v - 0x700;"),
    ("size = size - 0x600 + v;", "size = size - 0x600 + v + 1;"), ("node = free_list;", "node = free_list; sink(node);"), ("free_list = node->prev;", "free_list = node->prev; sink(node);"),
    ("      node = list_tail;\n", "      node = list_tail;\n      sink(2);\n"), ("Node *free_head;", "Node *free_head;\n  Node *t;"), ("u32 a0;", "u32 a0, a2;"),
    ("a0 = size - (node->addr - start);", "a0 = a0 + 1;"), ("rows[1][(u16) count] = size;", "rows[1][(u16) count] = size + 1;"), ("size = 0;", "size = 1;"),
    ("out->d = 0;", "out->d = size;"), ("out->c = rows[1][0];", "out->c = rows[1][0] + count;"), ("return;", "goto done;"), ("break;", "continue;"),
    ("  while (size != 0) {", "  switch (size) {\n  }\n  while (size != 0) {"), ("hi = start + size;", "hi = start + size; size++;"), ("node = next;", "node = next->next;"),
    ("if (free_list != NULL) {", "if (free_list) {"), ("Ent *e;", "Ent *e, *e2;"), ("u32 v;", "u32 v;\n  u32 n;"), ("u32 hi;", "u32 hi;\n  u32 m;"),
    ("      if (start < a1) {", "      if (start < a1 && a0 > 2) {"), ("count++;\n        size -= a0;\n      } else if", "size -= a0;\n      } else if"),
    ("#", "# "), ("start = arg1;", "start = arg1; a0 = 5;"), ("  count = 0;\n", "  count = 0;\n  a0 = 0;\n"),
]
RUN_EDITS = [
    ("  x = a + 1;", "  x = y + 1;"), ("  y = b + 2;", "  y = x + 2;"), ("  z = x;", "  z = a;"), ("  out->b = y;", "  out->b = x;"), ("  out->c[1] = 2;", "  out->c[0] = 2;"),
    ("  p[2] = a;", "  p[a] = a;"), ("  p[3] = b;", "  *p = b;"), ("  x++;", "  x += 2;"), ("  x++;", "  call(x);"), ("  y = 3;", "  y = z;"),
    ("  out->d = z;", "  out->d = z; out->e = 1; out->f = 2;"), ("  out->a = x;", "  out->a = x; out->b = 3;"), ("  s32 z;", "  s32 z;\n  s32 w = 4;"),
    ("  if (a) {", "  while (a) {"), ("  z = 4;", "  z = 4; goto out;"), ("  y = b + 2;", "  y = (b > 2) ? 1 : 2;"), ("  out->c[1] = 2;", "  out->c[1] = 2; out->c[2] = 3; out->c[3] = 4;"),
]


def args(rng):
    if rng.random() < 0.8:
        src, name = SOURCE, "lookup"
        src = common.mutate(rng, src, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    else:
        src, name = RUNS, "put"
        src = common.mutate(rng, src, RUN_EDITS, rounds=(0, 1, 1, 2, 3))
    if rng.random() < 0.02:
        src = src.replace("}", "", 1)
    return [src, name if rng.random() < 0.97 else "other"]


FUNCTIONS = {f"walk_shape_repairs.{n}": args for n in (
    "element_pointer_inline", "condition_capture", "value_reuse_before_branch", "arm_scoped_scratch", "reassociation_temp",
    "arm_handle_copy", "store_run_move", "chain", "variants")}
