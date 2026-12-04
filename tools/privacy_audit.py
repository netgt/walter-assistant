#!/usr/bin/env python3
"""Privacy gate for tracked files, staged changes, git messages and release notes.

Private literals live outside git in ~/.config/walter/privacy-denylist (one per line).
The public CI check additionally rejects common secret formats and non-placeholder contacts.
"""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
DENYLIST = Path(os.environ.get(
    "WALTER_PRIVACY_DENYLIST",
    str(Path.home() / ".config" / "walter" / "privacy-denylist"),
))

SECRETS = {
    "API key": re.compile(r"\bsk-[A-Za-z0-9_-]{16,}\b"),
    "GitHub token": re.compile(r"\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,})\b"),
    "private key": re.compile(r"-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----"),
    "JWT": re.compile(r"\beyJ[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}\."),
    "Bearer token": re.compile(r"(?i)\bBearer\s+[A-Za-z0-9._-]{20,}"),
}
EMAIL = re.compile(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b")
CAPABILITY_ID = re.compile(r"\b[a-z]+\.[a-z_]+@(?:com|org|net|ru)\.[A-Za-z0-9_.]+")
HANDLE = re.compile(r"(?<![\w@])@([A-Za-z][A-Za-z0-9_]{3,})")
QUOTED_HANDLE = re.compile(r"[\"']@([A-Za-z][A-Za-z0-9_]{3,})[\"']")
PHONE = re.compile(r"(?<!\d)\+7[\s()\-]*(?:\d[\s()\-]*){10}(?!\d)")
ALLOWED_EMAILS = {
    "test@example.com", "user@example.com", "a@b.ru", "a@yandex.ru", "b@yandex.ru",
    "a@gmail.com", "b@gmail.com", "a@yandex.com", "b@yandex.com", "alex@yandex.com", "b@example.com",
}
ALLOWED_HANDLES = {
    "username", "user", "recipient", "one", "two", "channel", "telegram", "markettwits", "telecommunal", "durov",
    "mipmap", "android", "drawable", "color", "string", "style", "layout", "id",
}


def private_literals() -> list[str]:
    if not DENYLIST.is_file():
        return []
    return [line.strip() for line in DENYLIST.read_text(encoding="utf-8").splitlines()
            if line.strip() and not line.lstrip().startswith("#")]


def scan_text(text: str, source: str, findings: list[str], public_message: bool = False) -> None:
    literals = private_literals()
    for lineno, line in enumerate(text.splitlines(), 1):
        folded = line.casefold()
        if any(literal.casefold() in folded for literal in literals):
            findings.append(f"{source}:{lineno}: private denylist entry")
        for label, pattern in SECRETS.items():
            if pattern.search(line):
                findings.append(f"{source}:{lineno}: {label}")
        for email in EMAIL.findall(CAPABILITY_ID.sub("", line)):
            if email.lower() not in ALLOWED_EMAILS and not email.lower().endswith("@system.gserviceaccount.com"):
                findings.append(f"{source}:{lineno}: non-placeholder email")
        handles = HANDLE.findall(line) if public_message else QUOTED_HANDLE.findall(line)
        for handle in handles:
            if handle.lower() not in ALLOWED_HANDLES:
                findings.append(f"{source}:{lineno}: non-placeholder @username")
        if PHONE.search(line):
            digits = re.sub(r"\D", "", line)
            if "79001234567" not in digits and "79000000000" not in digits:
                findings.append(f"{source}:{lineno}: phone number")


def run(cmd: list[str]) -> str:
    return subprocess.check_output(cmd, cwd=ROOT, text=True, errors="replace")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--all", action="store_true", help="scan all tracked text files")
    parser.add_argument("--staged", action="store_true", help="scan added lines in staged diff")
    parser.add_argument("--history-messages", action="store_true", help="scan visible commit messages")
    parser.add_argument("--release-file", type=Path, help="scan release notes before upload")
    args = parser.parse_args()
    if not any((args.all, args.staged, args.history_messages, args.release_file)):
        args.all = True
    findings: list[str] = []

    if args.all:
        for name in run(["git", "ls-files"]).splitlines():
            path = ROOT / name
            if not path.is_file() or path.stat().st_size > 2_000_000:
                continue
            try:
                text = path.read_text(encoding="utf-8")
            except (UnicodeDecodeError, OSError):
                continue
            scan_text(text, name, findings)
    if args.staged:
        diff = run(["git", "diff", "--cached", "--unified=0", "--diff-filter=ACMR"])
        added = "\n".join(line[1:] for line in diff.splitlines()
                          if line.startswith("+") and not line.startswith("+++"))
        scan_text(added, "staged diff", findings)
    if args.history_messages:
        scan_text(run(["git", "log", "--all", "--format=%H %s%n%b"]), "git history", findings, public_message=True)
    if args.release_file:
        scan_text(args.release_file.read_text(encoding="utf-8"), str(args.release_file), findings, public_message=True)

    if findings:
        print("Privacy audit FAILED:", file=sys.stderr)
        for finding in sorted(set(findings)):
            print(f"  {finding}", file=sys.stderr)
        print("Personal values are intentionally not printed. Replace them with neutral placeholders.", file=sys.stderr)
        return 1
    print("Privacy audit OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
