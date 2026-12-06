"""Check that the wake-word design document and the firmware source stay in sync.

Compares, in both directions:
  1. every `constexpr` parameter in voice_params.h against section 7 of the doc
  2. the log line field sets in section 8.1 against the printf format strings
  3. the default VOICE_STAGE in the doc snippet against the header

Usage: python3 scripts/check-voice-sync.py [--stage N]
Exit code is non-zero when anything is out of sync.
"""

import argparse
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
DOC = ROOT / "doc" / "作品4语音唤醒技术设计文档.html"
PARAMS = ROOT / "prototypes" / "voice_commands" / "voice_params.h"
SOURCES = [
    ROOT / "prototypes" / "voice_commands" / "recognizer.cpp",
    ROOT / "prototypes" / "voice_commands" / "voice_meter.cpp",
    ROOT / "prototypes" / "voice_commands" / "voice_decision.h",
    ROOT / "prototypes" / "voice_commands" / "voice_vocabulary.cpp",
    ROOT / "prototypes" / "voice_commands" / "voice_commands.ino",
]

# Line types whose output comes from esp-sr itself and carries no key=value fields.
LIBRARY_LINES = set()


def normalize(value):
    value = value.replace("\u2212", "-").replace("\u00a0", " ").strip()
    value = value.replace("`", "").replace("_", "").replace(" ", "")
    if re.fullmatch(r"-?\d+(\.\d+)?f", value):
        value = value[:-1]
    if re.fullmatch(r"-?\d+\.0+", value):
        value = value.split(".")[0]
    return value


def evaluate(expr, stage):
    """Resolve a constexpr expression at the given stage by keeping the true branch."""
    expr = expr.strip()
    ternary = re.fullmatch(r"\((VOICE_STAGE\s*>=\s*\d+)\)\s*\?\s*(.+?)\s*:\s*(.+)$", expr)
    if ternary:
        reached = stage >= int(re.search(r"\d+", ternary.group(1)).group())
        return evaluate(ternary.group(2) if reached else ternary.group(3), stage)
    compare = re.fullmatch(r"\((VOICE_STAGE\s*>=\s*(\d+))\)", expr)
    if compare:
        return "true" if stage >= int(compare.group(2)) else "false"
    return expr


def header_params():
    text = PARAMS.read_text(encoding="utf-8")
    found = {}
    for name, expr in re.findall(r"constexpr\s+[\w: ]+?\s+(k\w+)\s*=\s*([^;]+);", text):
        found[name] = expr
    return found


def doc_params():
    text = DOC.read_text(encoding="utf-8")
    found = {}
    for name, value in re.findall(
        r"<tr><td><code>(k\w+)</code></td><td>(?:<code>)?([^<]*)(?:</code>)?</td>", text
    ):
        found[name] = value
    return found


def doc_log_lines():
    text = DOC.read_text(encoding="utf-8")
    # Only section 8 is normative; later sections quote historical output.
    start = text.find('id="s8"')
    end = text.find('id="s9"')
    if start != -1 and end != -1:
        text = text[start:end]
    found = {}
    for line in text.splitlines():
        line = line.replace("<span class=\"cm\">", "").replace("</span>", "")
        line = re.sub(r"<[^>]+>", "", line).replace("&lt;", "<").replace("&gt;", ">")
        match = re.match(r"\s*VOICE ([a-z]+) (.*?)\s*$", line)
        if not match or match.group(1) in LIBRARY_LINES:
            continue
        fields = frozenset(re.findall(r"(\w+)=", match.group(2)))
        if fields:
            found.setdefault(match.group(1), set()).add(fields)
    return found


def code_log_lines():
    found = {}
    for path in SOURCES:
        text = path.read_text(encoding="utf-8").replace('\\"', "'").replace("\\\\", "")
        for kind, body in re.findall(r'"VOICE ([a-z]+) ([^"]*)"', text):
            if kind in LIBRARY_LINES:
                continue
            fields = frozenset(re.findall(r"(\w+)=", body))
            if fields:
                found.setdefault(kind, set()).add(fields)
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--stage", type=int, default=5,
                        help="stage used to resolve ternaries; the doc table lists the target stage (default: 5)")
    args = parser.parse_args()

    text = PARAMS.read_text(encoding="utf-8")
    default_stage = int(re.search(r"#define VOICE_STAGE (\d+)", text).group(1))
    stage = args.stage
    problems = []

    declared = header_params()
    documented = doc_params()
    missing = sorted(set(declared) - set(documented))
    extra = sorted(set(documented) - set(declared))
    for name in missing:
        problems.append(f"参数 {name} 在代码中存在，但文档第 7 节缺少该行")
    for name in extra:
        problems.append(f"参数 {name} 在文档中存在，但 voice_params.h 中没有定义")
    mismatched = []
    gated = {name for name, expr in declared.items() if "VOICE_STAGE" in expr}
    for name in sorted(set(declared) & set(documented)):
        if name in gated and stage != 5:
            continue  # gated values fall back by design; only the target stage is comparable
        code_value = normalize(evaluate(declared[name], stage))
        doc_value = normalize(documented[name])
        if code_value != doc_value:
            mismatched.append((name, code_value, doc_value))
            problems.append(f"参数 {name} 取值不一致：代码 {code_value} / 文档 {doc_value}")

    doc_lines = doc_log_lines()
    code_lines = code_log_lines()
    for kind in sorted(set(doc_lines) | set(code_lines)):
        if kind not in code_lines:
            problems.append(f"日志行 VOICE {kind} 在文档中出现，但源码里没有对应的 printf")
        elif kind not in doc_lines:
            problems.append(f"日志行 VOICE {kind} 在源码中出现，但文档第 8 节没有字段定义")
        elif doc_lines[kind] != code_lines[kind]:
            problems.append(f"日志行 VOICE {kind} 字段不一致：文档 {[sorted(s) for s in doc_lines[kind]]} / "
                            f"源码 {[sorted(s) for s in code_lines[kind]]}")

    doc_stage = re.search(r"#define VOICE_STAGE (\d+)", DOC.read_text(encoding="utf-8"))
    if not doc_stage:
        problems.append("文档 5.1 的 voice_params.h 片段缺少 VOICE_STAGE 定义")
    elif int(doc_stage.group(1)) != default_stage:
        problems.append(f"VOICE_STAGE 默认值不一致：代码 {default_stage} / 文档 {doc_stage.group(1)}")

    print(f"参数 {len(declared)} 项 / 日志行 {len(doc_lines)} 类 / 取值阶段 STAGE={stage}")
    if stage != 5:
        print(f"  分级参数 {len(gated)} 项在 STAGE<5 时按设计回退，不参与比对")
    if problems:
        for problem in problems:
            print(f"  [不同步] {problem}")
        print(f"\n发现 {len(problems)} 处不同步")
        return 1
    print("  全部一致")
    return 0


if __name__ == "__main__":
    sys.exit(main())
