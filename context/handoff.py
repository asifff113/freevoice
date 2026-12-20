#!/usr/bin/env python3
"""Pack the project's context into one file, HANDOFF.md, for an AI that
can't open the project folder.

Run from anywhere:  python context/handoff.py
Needs Python 3.8 or later and nothing else. It changes no file but HANDOFF.md.

It includes AGENTS.md, every .md file in context/, the files listed under
"Files needed" in STATE.md, and a short git summary. It stops if it finds
something that looks like a password or key. If that is a false alarm, add --force.
"""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CONTEXT = ROOT / "context"
OUT = ROOT / "HANDOFF.md"
MAX_FILE = 100_000  # bytes, for each file under "Files needed"
MAX_STATE_LINES = 60

INTRO = """Resume this project from the files below. Follow AGENTS.md.
You can't see the project folder, so ask for any file you need instead of
assuming what it contains. When I say "Wrap up", follow the section of
AGENTS.md called "If you can't edit files".
"""

SECRETS = [
    r"-----BEGIN [A-Z ]*PRIVATE KEY-----",
    r"\bAKIA[0-9A-Z]{16}\b",
    r"\bsk-[A-Za-z0-9_-]{20,}",
    r"\bgh[pousr]_[A-Za-z0-9]{30,}",
    r"\bgithub_pat_[A-Za-z0-9_]{30,}",
    r"\bAIza[0-9A-Za-z_-]{30,}",
    r"\bhf_[A-Za-z0-9]{30,}",
    r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
    r"""(?i)(?:password|passwd|secret|api_?key|token)["']?\s*[:=]\s*["'][^"'\s]{8,}["']""",
]


def git(*args):
    """Return git's output, or None if git or the repo is missing."""
    try:
        done = subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True,
                              text=True, encoding="utf-8", errors="replace")
    except OSError:
        return None
    return done.stdout.rstrip() if done.returncode == 0 else None


def read(path):
    return path.read_text(encoding="utf-8", errors="replace")


def needed_files(state, warnings):
    """Files listed under "Files needed", kept inside the project folder."""
    section = re.search(r"^## Files needed\s*$(.*?)(?=^## |\Z)", state, re.M | re.S)
    found = []
    for name in re.findall(r"^\s*[-*]\s+`([^`]+)`", section.group(1) if section else "", re.M):
        if name.startswith("<"):
            continue
        path = (ROOT / name).resolve()
        if ROOT not in path.parents:
            warnings.append(f"Skipped {name}: it is outside the project folder.")
        elif path.name.startswith(".env"):
            warnings.append(f"Skipped {name}: it probably holds secrets.")
        elif not path.is_file():
            warnings.append(f"Skipped {name}: STATE.md lists it, but there is no such file.")
        elif path.stat().st_size > MAX_FILE:
            warnings.append(f"Skipped {name}: too big to pack. Attach it yourself if needed.")
        elif b"\0" in path.read_bytes():
            warnings.append(f"Skipped {name}: not a text file. Attach it yourself if needed.")
        else:
            found.append(path)
    return found


def check_freshness(warnings):
    """Warn when work has happened since STATE.md was last updated."""
    last = git("log", "-1", "--format=%H", "--", "context/STATE.md")
    status = git("-c", "core.quotePath=false", "status", "--porcelain")
    if status is None:
        return  # not a Git repo, which is fine
    changed = [line[3:] for line in status.splitlines()]
    if any(name.startswith("context/") for name in changed) or not last:
        return  # STATE.md is being edited now, or was never committed
    newer = git("rev-list", "--count", f"{last}..HEAD") or "0"
    if newer != "0":
        warnings.append(f"STATE.md may be out of date: {newer} commit(s) since it last changed.")
    if changed:
        warnings.append(f"STATE.md may be out of date: {len(changed)} uncommitted change(s) since.")


def check_pushed(warnings):
    """If the project has an online repo, warn when it isn't up to date."""
    if git("rev-parse", "HEAD") is None or not git("remote"):
        return  # kept on this computer only, which is fine
    if git("status", "--porcelain"):
        warnings.append("Uncommitted changes. The online repo doesn't have them.")
    ahead = git("rev-list", "--count", "@{u}..HEAD")
    if ahead is None:
        warnings.append("This branch has never been pushed to the online repo.")
    elif ahead != "0":
        warnings.append(f"{ahead} commit(s) not pushed to the online repo.")
    if (git("rev-list", "--count", "HEAD..@{u}") or "0") != "0":
        warnings.append("The online repo has newer work. Pull before you continue.")


def main():
    warnings = []
    agents, project, state_file = ROOT / "AGENTS.md", CONTEXT / "PROJECT.md", CONTEXT / "STATE.md"
    missing = [p.relative_to(ROOT).as_posix() for p in (agents, project, state_file) if not p.is_file()]
    if missing:
        sys.exit("Stopped. Missing: " + ", ".join(missing))

    state = read(state_file)
    first = [agents, project, state_file]
    files = first + [p for p in sorted(CONTEXT.glob("*.md")) if p not in first]
    files += [p for p in needed_files(state, warnings) if p not in files]

    parts, secrets = [INTRO], []
    for path in files:
        name, text = path.relative_to(ROOT).as_posix(), read(path)
        for number, line in enumerate(text.splitlines(), 1):
            if any(re.search(pattern, line) for pattern in SECRETS):
                secrets.append(f"{name}, line {number}")
        if path == agents or path.parent == CONTEXT:
            visible = re.sub(r"<!--.*?-->", "", text, flags=re.S)
            blanks = re.findall(r"<(?!https?:|/)[^<>\n]+>", visible)
            if blanks:
                warnings.append(f"{name} has {len(blanks)} unfilled placeholder(s), such as {blanks[0]}")
        parts.append(f"===== FILE: {name} =====\n\n{text.rstrip()}\n")

    if secrets and "--force" not in sys.argv[1:]:
        sys.exit("Stopped, nothing written. This looks like a password or key:\n  "
                 + "\n  ".join(secrets) + "\nRemove it, or add --force if it is a false alarm.")

    if len(state.splitlines()) > MAX_STATE_LINES:
        warnings.append(f"STATE.md has {len(state.splitlines())} lines. Trim it to about {MAX_STATE_LINES}.")
    check_freshness(warnings)
    check_pushed(warnings)

    log = git("log", "-5", "--oneline")
    if log:
        changes = git("-c", "core.quotePath=false", "status", "--short") or "none"
        parts.append(f"===== GIT =====\n\nBranch: {git('branch', '--show-current')}\n\n"
                     f"Last commits:\n{log}\n\nUncommitted changes:\n{changes}\n")

    OUT.write_text("\n".join(parts), encoding="utf-8")
    print(f"Wrote HANDOFF.md: {len(files)} files, about {OUT.stat().st_size // 4:,} tokens.")
    for warning in warnings:
        print("Warning: " + warning)


if __name__ == "__main__":
    main()
