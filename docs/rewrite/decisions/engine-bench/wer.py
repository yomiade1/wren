"""WER with one normaliser applied to reference and hypothesis alike.

Normalisation: lowercase; '%' -> ' percent'; '$N' -> 'N dollars'; '&' -> 'and'; 'dr' -> 'doctor';
':' between digits and '-' become spaces; thousands commas removed; other punctuation except
apostrophes dropped; English number words converted to digits (runs like 'twelve hundred' ->
'1200', 'three thirty' -> '3 30'); whitespace collapsed.
"""
import re

UNITS = {w: i for i, w in enumerate("zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen".split())}
TENS = {w: 10 * i for i, w in enumerate("_ _ twenty thirty forty fifty sixty seventy eighty ninety".split()) if w != "_"}
SCALES = {"hundred": 100, "thousand": 1000, "million": 1_000_000}


def _numbers(words):
    out, cur, total, last = [], None, 0, None  # last: 'unit' | 'teen' | 'tens' | 'scale'

    def flush():
        nonlocal cur, total, last
        if cur is not None or total:
            out.append(str(total + (cur or 0)))
        cur, total, last = None, 0, None

    for w in words:
        if w in UNITS:
            v = UNITS[w]
            kind = "teen" if v >= 10 else "unit"
            if last in ("unit", "teen") or (last == "tens" and kind == "teen"):
                flush()
            cur = (cur or 0) + v
            last = kind
        elif w in TENS:
            if last in ("unit", "teen", "tens"):
                flush()
            cur = (cur or 0) + TENS[w]
            last = "tens"
        elif w in SCALES and (cur is not None or total):
            s = SCALES[w]
            if s == 100:
                cur = (cur or 1) * 100
            else:
                total += (cur or 1) * s
                cur = None
            last = "scale"
        elif w == "and" and last == "scale":
            continue
        else:
            flush()
            out.append(w)
    flush()
    return out


def normalise(text: str) -> list[str]:
    t = text.lower()
    t = re.sub(r"(\d),(\d{3})", r"\1\2", t)
    t = re.sub(r"\$(\d+(?:\.\d+)?)", r"\1 dollars", t)
    t = t.replace("%", " percent").replace("&", " and ")
    t = re.sub(r"(\d):(\d)", r"\1 \2", t)
    t = t.replace("-", " ")
    t = re.sub(r"[^\w\s']", " ", t)
    t = re.sub(r"\bdr\b", "doctor", t)
    words = [w.strip("'") for w in t.split()]
    return _numbers([w for w in words if w])


def edits(ref: list[str], hyp: list[str]) -> int:
    prev = list(range(len(hyp) + 1))
    for i, r in enumerate(ref, 1):
        cur = [i] + [0] * len(hyp)
        for j, h in enumerate(hyp, 1):
            cur[j] = min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (r != h))
        prev = cur
    return prev[-1]


if __name__ == "__main__":
    assert normalise("Send $1,200 to Dr. Okafor at 3:30.") == ["send", "1200", "dollars", "to", "doctor", "okafor", "at", "3", "30"]
    assert normalise("twelve hundred dollars at three thirty") == ["1200", "dollars", "at", "3", "30"]
    assert normalise("eighteen percent, nine fifteen") == ["18", "percent", "9", "15"]
    assert normalise("version two before") == ["version", "2", "before"]
    assert edits(["a", "b", "c"], ["a", "x", "c", "d"]) == 2
    print("wer.py self-test ok")
