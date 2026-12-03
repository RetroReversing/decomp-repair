"""Generators for scaffold_strip: the module test's search-made insertion function (a union, identical arms, copies of `(u8) group`, word
locals every use truncates), its fences, volatile/shadow locals and edits of all of them. Four functions: strip, unfence, plain, variants."""
import importlib

from . import common

_t = importlib.import_module("test_scaffold_strip")
HEADER, SOURCE = _t.HEADER, _t.SOURCE
FENCES = ('int g;\nvoid f(int *p, int n) {\n    do { *p = 1; do { g = 2; } while (0); } while (0);\n'
          '    do { if (n) break; g = 3; } while (0);\n    do { g = 4; } while (n);\n}\n')
ARMS = 'int g;\nvoid f(int x) {\n    do { if (x) { g = 1; } else { g = 1; } } while (0);\n}\n'
POLLUTED = """int check(int);
int decide(int mode, int x)
{
    unsigned char r2;
    unsigned char f4;
    f4 = 0;
    if (mode == 0)
    {
        volatile char f4;
        if (x > 0)
        {
            f4 = 1;
        }
        if (f4)
        {
            return 2;
        }
        return 1;
    }
    else if (mode == 1)
    {
        unsigned char r2;
        r2 = check(x);
        if (r2)
        {
            return 3;
        }
    }
    return 0;
}
"""
MMIO = 'void poll(void) {\n    volatile unsigned char pad[8];\n    *(volatile int *)0x80000000 = 1;\n}\n'
LOOPS = """extern u8 tbl[];
extern u16 wide[];
u32 scan(u8 *p, s32 n, s32 k)
{
  u32 idx;
  u32 count;
  u32 acc;
  s32 i;
  idx = (u8) k;
  count = 0;
  acc = (u16) n;
  for (i = 0; i < n; i++)
  {
    if (p[i] == tbl[idx])
    {
      count = count + 1;
    }
    acc = acc + (u8) idx;
  }
  while (count > 3)
  {
    count = count - 1;
    if (acc == 0)
    {
      break;
    }
  }
  do
  {
    acc = (u16) (acc + wide[idx]);
  }
  while (acc > 100);
  return count + acc;
}
"""
SIMPLE = """u8 pick(register u8 *p, s32 k)
{
  u32 a;
  u32 b;
  a = (u8) k;
  b = a;
  if (p[0]) { p[a] = 1; } else { p[a] = 1; }
  return p[b];
}
"""
EDITS = [
    ("  } store = {&nodes[slot]};", "  } store = {&nodes[slot]};\n  store.value = 1;"), ("register Entry *entry", "Entry *entry"), ("u32 slot = entry->slot;", "u32 slot;"),
    ("u32 current;", "u16 current;"), ("u32 key;", "u8 key;"), ("u32 key;", "s32 key;"), ("key = (u16) current;", "key = current;"), ("u8 next;", "u32 next;"),
    ("same((u8) group)", "same(group)"), ("same((u8) group)", "same(same((u8) group))"), ("(long long) current", "(s64) current"), ("[(long long) current]", "[current]"),
    ("release(entry);", "goto out;\n    release(entry);"), ("release(entry);", "{ u32 tmp; release(entry); }"), ("release(entry);", "release(&entry);"),
    ("current = (u8) group;", "current = (u8) group; group = 3;"), ("  firstOfGroup[(u8) group] = slot;", "  group = 3;\n  firstOfGroup[(u8) group] = slot;"),
    ("position = (u8) group;", "position = (u8) group; position++;"), ("ordered = (u16) store.value;", "ordered = (u16) store.value + 1;"), ("u32 value;", "u32 value; u16 half;"),
    ("  union\n", "  volatile union\n"), ("  u16 previous;", "  volatile u16 previous;"), ("if (group)", "if (group > 1)"), ("if (current)", "if (current == 2)"),
    ("else\n  {\n    entry->group = (u8) group;", "else\n  {\n    entry->group = (u16) group;"), ("u16 head;", "u32 head;"), ("head = listHead;", "head = listHead; listHead = head;"),
    ("void insert", "inline void insert"), ("inline static u8 same(u8 arg0)", "inline static u8 same(u8 arg0, u8 b)"), ("  return arg0;", "  return arg0 + 1;"),
    ("slot", "slot2"), ("#", "# "), ("{\n  u32 slot", "{\n#if 1\n  u32 slot"), ("u16 head;", "u16 head;\n  u8 *ptr;"), ("(u8) group", "(s8) group"), ("(u8) group", "(group)"),
    ("store.pointer->used == 1", "store.pointer->used == 1 && &current"), ("current = head;", "current = head; &current;"), ("break;", "break;\n          continue;"),
]
EDITS_SMALL = [
    ("do { *p = 1;", "do { *p = 1; break;"), ("while (0)", "while (1)"), ("do { g = 4; } while (n);", "do { g = 4; } while (0);"), ("do { g = 2; }", "do { continue; }"),
    ("if (x) { g = 1; } else { g = 1; }", "if (x) { g = 1; } else { g = 2; }"), ("if (x)", "if (x++)"), ("void f", "int f"), ("do {", "do{"), ("while (0);", "while ( 0 ) ;"),
    ("volatile char f4;", "volatile char f4 = 1;"), ("volatile char f4;", "char f4;"), ("    return 0;\n", "    return f4;\n"), ("r2 = check(x);", "r2 = 200;"), ("r2 = check(x);", "r2 = 010;"),
    ("r2 = check(x);", "r2 = 0x7F;"), ("r2 = check(x);", "r2 = 0; r2++;"), ("unsigned char r2;\n        r2", "unsigned char r2;\n        &r2; r2"), ("unsigned char r2;", "signed char r2;"),
    ("u32 acc;", "u8 acc;"), ("acc = (u16) n;", "acc = n;"), ("count = count + 1;", "count++;"), ("count = 0;", "count = 0; count = 1;"), ("for (i = 0; i < n; i++)", "for (;;)"),
    ("for (i = 0; i < n; i++)", "for (i = 0; i < n; i = i + 1)"), ("break;", "continue;"), ("u32 a;", "u16 a;"), ("b = a;", "b = a + 1;"), ("a = (u8) k;", "a = (u8) k; k = 2;"),
    ("register u8 *p", "u8 *p"), ("return p[b];", "return p[a];"), ("idx = (u8) k;", "idx = (u8) k; idx = idx + 1;"), ("u32 idx;", "u32 idx;\n  u32 idx2;"), ("  u8 pad", "  u8 pad"),
]
BASES = [(SOURCE, "insert", HEADER, EDITS), (SOURCE, "insert", "", EDITS), (SIMPLE, "pick", "", EDITS_SMALL), (SIMPLE, "pick", "", EDITS_SMALL), (LOOPS, "scan", "extern u16 wide2[];\n", EDITS_SMALL),
         (LOOPS, "scan", "", EDITS_SMALL), (POLLUTED, "decide", "", EDITS_SMALL), (POLLUTED, "decide", "", EDITS_SMALL), (FENCES, "f", "", EDITS_SMALL), (ARMS, "f", "", EDITS_SMALL), (MMIO, "poll", "", EDITS_SMALL)]


def _case(rng):
    base, name, header, edits = rng.choice(BASES)
    src = common.mutate(rng, base, edits, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .04:
        name = "missing"
    return src, name, header


def strip_args(rng):
    return list(_case(rng))


def unfence_args(rng):
    src, name, _ = _case(rng)
    return [src, name]


FUNCTIONS = {
    "scaffold_strip.strip": strip_args,
    "scaffold_strip.unfence": unfence_args,
    "scaffold_strip.plain": strip_args,
    "scaffold_strip.variants": strip_args,
}
