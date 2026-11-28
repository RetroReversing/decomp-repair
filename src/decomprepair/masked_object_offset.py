"""Stage the masked object index before calculating its live byte offset.

One MIPS O1 case kept a record offset across calls. Staging its already-masked
index and assigning the offset in a one-shot scope changed its linked score
from 610 to 550. The index and offset both feed real address calculations; the
scope itself is compiler-matching scaffolding.
"""
import re

from .csource import _blank
from .integer_repair_support import IDENT, edit, view
from .pointer_pair_repairs import qualified_types

FAMILY = 'masked_object_offset'


def variants(source, name, header='', flags=None):
    flags = flags.split() if isinstance(flags, str) else list(flags or ())
    if '-mgp32' not in flags or any(x.startswith(('-D', '-include', '-imacros', '-Wp,', '-Xpreprocessor', '@', '-mgp64'))
                                    or (x.startswith('-mabi') and x not in ('-mabi=32', '-mabi=o32')) for x in flags):
        return []
    clean = _blank(source)
    context = clean + '\n' + _blank(header)
    if ('u32' in qualified_types(context)
            or re.search(r'(?m)^\s*#\s*(?:include|if|ifdef|ifndef|elif|else|endif|undef)\b|\b(?:volatile|_Atomic|asm|__asm__)\b', clean)
            or re.search(r'(?m)^\s*#\s*(?:define\s+(?:u32|__repair_\w+)|include|import)\b', _blank(header))
            or re.search(r'(?m)^\s*#\s*define\s+(?:u32|__repair_\w+)\b', clean)):
        return []
    part = view(source, name)
    if not part or re.search(r'\b__repair_masked_index\b', context):
        return []
    pattern = re.compile(rf'\bu32\s+__repair_object_offset\s*=\s*\(\s*(?P<arg>{IDENT})\s*&\s*(?:0[xX]0*FFFF|65535)\s*\)\s*\*\s*sizeof\s*\(\s*(?P<record>{IDENT})\s*\)\s*;')
    result = []
    for m in pattern.finditer(clean, part.opening, part.end):
        if re.search(rf'(?m)^\s*#\s*define\s+(?:{re.escape(m["arg"])}|{re.escape(m["record"])})\b', context):
            continue
        text = (f'u32 __repair_object_offset, __repair_masked_index; '
                f'__repair_masked_index = {m["arg"]} & 0xFFFF; '
                f'do {{ __repair_object_offset = __repair_masked_index * sizeof({m["record"]}); }} while (0);')
        result.append((FAMILY, edit(source, [(m.start(), m.end(), text)])))
    return result[:6]


REPAIR = {'families': (FAMILY,), 'variants': variants, 'needs': ('source', 'name', 'header', 'flags'),
          'archs': ('mips',)}
