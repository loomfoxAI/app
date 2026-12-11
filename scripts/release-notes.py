#!/usr/bin/env python3
"""Drafts a release's notes in the layout docs/RELEASING.md describes.

    scripts/release-notes.py v0.1.1              # since v0.1.1, up to origin/main
    scripts/release-notes.py v0.1.1 v0.1.2       # between two refs
    scripts/release-notes.py v0.1.1 --version 0.1.2 > notes.md

It writes the parts that follow from git and GitHub: the downloads, "Recent releases" (the
headline items of the last two releases) and "What's Changed" (every commit, grouped by area,
linked to the commit). The parts people read first, the headline, "New in this release", "Bug
fixes" and "Coming soon", come out as TODO lines: someone writes those by hand, from the list
below them. Each commit names who made it, and "Contributors" lists everyone, with their
GitHub account where one is known. It prints to stdout and uploads nothing.
"""

import argparse
import json
import re
import subprocess
import sys

REPO = "loomfoxAI/loomfox"

# Checked in order; a commit goes in the first group that matches. `subject` is a regex on the
# commit subject, `paths` are prefixes of the files it changed (all of them, for `only`).
GROUPS = [
    ("🧪", "Tests & tooling", "Tests, scripts and CI.",
     dict(subject=r"^(cli tests?|tests?|screenshot|ci)\b",
          only=["crates/loomfox-cli/tests/", "scripts/", ".github/", "bench/"])),
    ("🪟", "Windows & Linux", "Loomfox on Windows and Linux, alongside the Mac.",
     dict(subject=r"\b(windows|linux|wsl)\b")),
    ("🔒", "Git, worktrees & pull requests",
     "How tasks get their worktree, branch and pull request, and how pushes stay safe.",
     dict(subject=r"\b(push|fetch|pull request|pr|worktree|branch|archive|gh|credential|refspec)\b",
          paths=["crates/loomfox-core/src/git.rs", "crates/loomfox-core/src/pr.rs",
                 "crates/loomfox-core/src/task.rs", "crates/loomfox-core/src/worktree_setup.rs"])),
    ("🦊", "Bots & agents", "The bots you hire, and the agents they run on.",
     dict(paths=["crates/loomfox-agents/", "crates/loomfox-host/", "crates/loomfox-term/"],
          subject=r"\b(agent status|runtime|session)\b")),
    ("⌨️", "Command line", "The `loomfox` command.", dict(paths=["crates/loomfox-cli/src/"])),
    ("🏢", "App", "Companies, Code and Market in the Loomfox app.", dict(paths=["app/"])),
    ("📚", "Docs", "README, guides and notices.",
     dict(only=["README.md", "docs/", "THIRD_PARTY_NOTICES.md", "CONTRIBUTING.md"])),
]
OTHER = ("🧰", "Other", "Everything else.")


def run(*args):
    return subprocess.run(args, check=True, capture_output=True, text=True).stdout


def commits(base, head):
    out = run("git", "log", "--reverse", "--no-merges",
              "--format=%x00%H%x01%h%x01%s%x01%an%x01%ae%x01%(trailers:key=Co-authored-by,valueonly,separator=%x02)",
              "--name-only", f"{base}..{head}")
    for chunk in out.split("\0")[1:]:
        meta, _, files = chunk.partition("\n")
        full, short, subject, name, email, trailers = meta.split("\x01")
        people = [(name, email, full)]
        for t in filter(None, (x.strip() for x in trailers.split("\x02"))):
            m = re.match(r"(.*?)\s*<(.+?)>", t)
            if m:
                people.append((m[1], m[2], full))
        yield full, short, subject, [f for f in files.splitlines() if f], people


class Who:
    """Turns a commit's author and co-authors into GitHub handles. A GitHub noreply address
    names its account; any other address is looked up once through a commit it signed. An
    address with no account (an AI co-author, say) keeps its plain name."""

    def __init__(self):
        self.by_email = {}

    def handle(self, name, email, sha):
        key = email.lower()
        if key not in self.by_email:
            self.by_email[key] = self._lookup(name, email, sha)
        return self.by_email[key]

    @staticmethod
    def _lookup(name, email, sha):
        m = re.match(r"(?:\d+\+)?(.+)@users\.noreply\.github\.com$", email, re.I)
        if m:
            return m[1]
        try:
            data = json.loads(run("gh", "api", f"repos/{REPO}/commits/{sha}",
                                  "--jq", "{a: .author.login, e: .commit.author.email}"))
            if data.get("e", "").lower() == email.lower() and data.get("a"):
                return data["a"]
        except (subprocess.CalledProcessError, FileNotFoundError, json.JSONDecodeError):
            pass
        return None

    @staticmethod
    def show(handle, name):
        if handle is None:
            return name
        if handle.endswith("[bot]"):
            return f"[{handle}](https://github.com/apps/{handle[:-5]})"
        return f"@{handle}"


def group_of(subject, files):
    for emoji, name, blurb, rule in GROUPS:
        if "only" in rule:
            if files and all(any(f.startswith(p) for p in rule["only"]) for f in files):
                return emoji, name, blurb
            if not ("subject" in rule and re.search(rule["subject"], subject, re.I)):
                continue
            return emoji, name, blurb
        hit_subject = "subject" in rule and re.search(rule["subject"], subject, re.I)
        hit_paths = any(f.startswith(p) for f in files for p in rule.get("paths", []))
        if hit_subject or hit_paths:
            return emoji, name, blurb
    return OTHER


def recent_releases(before_tag, count=2):
    """The headline items of the last `count` releases up to and including `before_tag`."""
    try:
        listed = json.loads(run("gh", "release", "list", "-R", REPO, "--limit", "20",
                                "--json", "tagName,isDraft,isPrerelease"))
    except (subprocess.CalledProcessError, FileNotFoundError):
        return []
    tags = [r["tagName"] for r in listed if not r["isDraft"]]
    if before_tag in tags:
        tags = tags[tags.index(before_tag):]
    found = []
    for tag in tags[:count]:
        body = json.loads(run("gh", "release", "view", tag, "-R", REPO, "--json", "body"))["body"]
        # New layout: the bold titles under "New in this release". Older notes: their first bullets.
        section = body.split("### New in this release", 1)
        if len(section) == 2:
            items = re.findall(r"^- (\S+) \*\*(.+?):?\*\*", section[1].split("\n### ", 1)[0], re.M)
            lines = [f"{e} {t.rstrip(':')}" for e, t in items]
        else:
            # Older notes: the bullets under their "New since" line, else their first sentence.
            part = re.split(r"^\*\*New since.*$", body, maxsplit=1, flags=re.M)
            if len(part) == 2:
                lines = [re.sub(r"\*\*|`", "", l[2:]).rstrip(".")
                         for l in part[1].splitlines() if l.startswith("- ")]
            else:
                lines = [body.strip().split("\n", 1)[0].split(":")[0].rstrip(".")]
        found.append((tag, lines[:3]))
    return found


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("base", help="the last release's tag, e.g. v0.1.1")
    ap.add_argument("head", nargs="?", default="origin/main")
    ap.add_argument("--version", help="this release's version (default: the workspace's)")
    a = ap.parse_args()

    version = a.version or re.search(r'^version = "(.+)"', open("Cargo.toml").read(), re.M)[1]
    tag = f"v{version}"
    grouped = {}
    who = Who()
    tally = {}  # shown name -> commits they made or co-wrote
    for full, short, subject, files, people in commits(a.base, a.head):
        names = []
        for name, email, sha in people:
            shown = Who.show(who.handle(name, email, sha), name)
            if shown not in names:
                names.append(shown)
                tally[shown] = tally.get(shown, 0) + 1
        grouped.setdefault(group_of(subject, files), []).append((full, short, subject, names))
    if not grouped:
        sys.exit(f"No commits in {a.base}..{a.head}.")

    # Tooling is matched first but listed last: it matters least to the people reading.
    order = [g[:3] for g in GROUPS[1:]] + [GROUPS[0][:3], OTHER]
    o = []
    w = o.append
    w("## TODO: the headline, the release's two or three biggest changes in one line ✨\n")
    w("TODO: one or two sentences on what's new, for someone deciding whether to update.\n")
    w("### New in this release\n")
    w("- TODO **Feature, as the user sees it:** What it does and where to find it, in plain words. "
      "One bullet per feature the user can notice, biggest first.\n")
    w("### Downloads\n")
    w(f"- **Mac, Apple Silicon** (M1 and later): `Loomfox-{version}-macos-arm64.zip`. Signed and notarized by Apple.")
    w(f"- **Mac, Intel**: `Loomfox-{version}-macos-x86_64.zip`. Signed and notarized by Apple.")
    w(f"- **Windows 10 and 11, x64**: `Loomfox-{version}-windows-x64.zip`. Unzip it and open "
      "`loomfox-app.exe`. It isn't code-signed yet, so SmartScreen may say \"unknown publisher\": "
      "choose **More info › Run anyway**.")
    w(f"- **Linux, x86_64**: `Loomfox-{version}-linux-x86_64.tar.gz`. Unpack it and run `./loomfox-app`.\n")
    w("Each download holds the app and the `loomfox` command. Check yours against `SHA256SUMS`.\n")
    recent = recent_releases(a.base)
    if recent:
        w("### Recent releases\n")
        for t, lines in recent:
            w(f"**[{t}](https://github.com/{REPO}/releases/tag/{t})**")
            for line in lines:
                w(f"- {line}")
            w("")
    w("### Bug fixes & performance\n")
    w("- TODO **Area:** The fixes in this area, as one sentence the user would recognize.\n")
    w("## Coming soon\n")
    w("- TODO: what's next, only what is really being built\n")
    w("---\n")
    w("## What's Changed\n")
    for key in order:
        if key not in grouped:
            continue
        emoji, name, blurb = key
        w(f"### {emoji} {name}\n")
        w(f"*{blurb}*\n")
        for full, short, subject, names in grouped[key]:
            w(f"- {subject} by {', '.join(names)} ([`{short}`](https://github.com/{REPO}/commit/{full}))")
        w("")
    w("### Contributors\n")
    w("*Everyone who made or co-wrote a commit in this release, most commits first.*\n")
    for shown, n in sorted(tally.items(), key=lambda kv: (-kv[1], kv[0].lower())):
        w(f"- {shown}: {n} commit{'s' if n != 1 else ''}")
    w("")
    w(f"**Full Changelog**: https://github.com/{REPO}/compare/{a.base}...{tag}")
    print("\n".join(o))


if __name__ == "__main__":
    main()
