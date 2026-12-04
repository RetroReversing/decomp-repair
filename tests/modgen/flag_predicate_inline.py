"""Generators for flag_predicate_inline (tests/module_diff.py): a sound-sequence slot check, mutated."""
from . import common

NAMES = ["run", "func_8000C000", "f"]

SOURCE = '''/* é */
typedef unsigned char u8;
typedef int s32;
extern u8 gTable[];
void set(s32);

void run(u8 *voice, s32 limit)
{
  s32 id;
  u8 channel;
  u8 a;
  u8 b;
  s32 owned;
  id = *((s32 *) (voice + 0x60));
  if (id != -1)
  {
    channel = voice[0x4A];
    owned = 0;
    if (channel != 0xFF)
    {
      a = id & 0xFF;
      b = gTable[a];
      owned = 0;
      if (a == b)
      {
        owned = 1;
      }
    }
  }
  else
  {
    owned = 0;
  }
  if (owned & 0xFF)
  {
    set(id);
  }
}
'''

NO_ELSE = '''
void run(s32 x, s32 *p)
{
  s32 flag;
  s32 t;
  flag = 0;
  if (x > 3)
  {
    t = *p;
    if (t == x)
      flag = 1;
  }
  if (flag)
    set(x);
}
'''

TWO_ARMS = '''
static s32 g;
void run(s32 x, s32 y)
{
  s32 ok;
  if (x == y) ok = 1; else ok = 0;
  if (ok != 0) { g = x; }
  if (x) { if (y) ok = 1; else ok = 0; } else { ok = 0; }
  if (ok) { g = y; }
}
'''

EDITS = [
    ("owned = 1;", "owned = 1;\n        set(0);"), ("        owned = 0;\n    }", "    }"), ("a == b", "a == limit"), ("a == b", "a == b && limit"),
    ("b = gTable[a];", "b = gTable[a]; limit = 1;"), ("b = gTable[a];", "b = gTable[a]; limit++;"), ("b = gTable[a];", "b = gTable[a]; limit += 2;"),
    ("b = gTable[a];", "b = gTable[a]; func(&limit);"), ("channel != 0xFF", "channel != 0xFF && voice"), ("if (owned & 0xFF)", "if (owned)"),
    ("if (owned & 0xFF)", "if (owned == 1)"), ("  s32 owned;", "  s32 owned;\n  s32 extra;"), ("u8 channel;", "u8 channel, other;"),
    ("owned = 0;\n    if", "owned = 0;\n    use(owned);\n    if"), ("owned = 1;", "owned = 2;"), ("owned = 1;", "return;"), ("owned = 1;", "goto out;"),
    ("      a = id & 0xFF;", "out:\n      a = id & 0xFF;"), ("id != -1", "id != -1 && gOther"), ("s32 id;", "register s32 id;"), ("u8 *voice", "u8 *voice, s32 q"),
    ("u8 *voice", "void"), ("static", ""), ("owned = 1;\n      }", "owned = 1;\n      } else { owned = 0; }"), ("  else\n  {\n    owned = 0;\n  }", ""),
    ("  else\n  {\n    owned = 0;\n  }", "  else\n  {\n    owned = 1;\n  }"), ("set(id);", "set(id); owned = 0;"), ("run(", "run ("), ("#", "#"),
    ("if (a == b)", "if (a == b) // c)"), ("set(s32);", "set(s32);\nvoid run_flag(void);"), ("u8 b;", "s32 b;"), ("id = *", "id = (s32) *"),
    ("(voice + 0x60)", "(voice + 0x60) /* ( */"), ("if (id != -1)\n  {", "if (id != -1\n  {"),
]


def args(rng):
    name = rng.choice(NAMES)
    r = rng.random()
    if r < 0.03:
        return [common.c_text(rng, 20), name]
    base = rng.choice([SOURCE] * 6 + [NO_ELSE, TWO_ARMS, "typedef int s32;\n" + NO_ELSE + TWO_ARMS.replace("run", "other")])
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < 0.3:
        src = src.replace("owned", "ok").replace("flag", "ok")
    fn = name if rng.random() < 0.95 else "other"
    return [src.replace("run", fn), name]


FUNCTIONS = {"flag_predicate_inline.variants": args}
