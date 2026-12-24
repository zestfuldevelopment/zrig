#!/usr/bin/env python3
"""Say whether a pull request changes only Markdown files, compared with main.

GitHub checks a pull request out as a merge of its head into main, so the
difference from that merge's first parent is everything the pull request would
change on main, however many pushes it took. Needs a checkout two commits deep.

Writes markdown_only=true or false to $GITHUB_OUTPUT. It says false for a push,
and whenever it cannot tell.
"""

import os
import subprocess


def git(*args):
    return subprocess.run(["git", *args], check=True, capture_output=True).stdout


def markdown_only():
    if os.environ["GITHUB_EVENT_NAME"] != "pull_request":
        return False
    commits = git("rev-list", "--parents", "-n", "1", "HEAD").decode().split()
    if len(commits) != 3 or commits[2] != os.environ["PR_HEAD_SHA"]:
        print("::warning::the checkout is not this pull request merged into main")
        return False
    # --no-renames, so that a source file renamed to .md still counts as changed.
    changed = git("diff", "--name-only", "--no-renames", "-z", commits[1], "HEAD")
    paths = [path for path in changed.split(b"\0") if path]
    for path in paths:
        print(path.decode(errors="replace"))
    return bool(paths) and all(path.endswith(b".md") for path in paths)


try:
    skip = markdown_only()
except Exception as error:
    print(f"::warning::cannot tell what changed, so nothing is skipped: {type(error).__name__}: {error}")
    skip = False
answer = "true" if skip else "false"
print(f"markdown_only={answer}")
with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
    output.write(f"markdown_only={answer}\n")
