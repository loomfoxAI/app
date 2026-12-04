---
name: loomfox-cli
description: Work with Loomfox from the command line through `loomfox`: list and create projects, foxes and tasks, start agents on a task in their own git branch, read and steer their sessions, review the diff and merge. Use when the user mentions Loomfox, a Loomfox task or fox, or asks to hand work to another agent in Loomfox.
---

# Loomfox CLI

`loomfox` drives the same data and sessions as the Loomfox app. What you do here shows up in
the app live: a task you create is a row in the sidebar, an agent you launch is a tab in it.

Run `loomfox agent-context` once for every command and option as JSON. Add `--json` to any
command for machine-readable output. Errors exit 1 with a message on stderr.

## Concepts

- **Company**: a folder of projects and foxes. `--company ID` picks one; it is remembered.
- **Project**: `code` (a git repository) or `folder`. Named by its id (`loomfox project list`).
- **Task**: work on a project, named by its number. In a code project a started task has its
  own folder and branch `task/{n}-{slug}`, so tasks never step on each other. Statuses:
  todo, doing, review, done (after merge), discarded.
- **Fox**: an agent profile (name, role, portrait), named by its id.
- **Session**: a program in the session host, named by its number (`loomfox agent list`).

## The usual flow

```sh
loomfox task create --project booking --title "Add SMS reminders" \
  --body "Text guests an hour before their booking." --fox ren --agent claude
loomfox agent launch --project booking --task 5        # prints the session number
loomfox agent wait 3 --until idle --timeout 900        # exit 2 on timeout
loomfox agent read 3 --lines 40                        # the screen, as text
loomfox agent send 3 "Also cover cancellations." --enter
loomfox task diff 5                                    # review the changes
loomfox task move 5 --status review
loomfox task merge 5 --commit-all                      # into its base; folder and branch removed
```

## Rules

- Merge only after reading `task diff`. If merge reports conflicts, say which files and stop;
  don't force anything.
- `task discard` refuses uncommitted work; use `--force` only when the user said to drop it.
- `project remove ID` only takes the project out of Loomfox; its files stay. Add `--trash` only
  when the user asked to delete a project Loomfox made (a folder of their own is never moved).
  `project rename`, `project hide` and `project unhide` change only what the app shows.
- `agent send` and `agent keys` go only to running sessions. Don't type into a session the
  user is working in unless asked.
- `agent keys 3 ctrl-c` interrupts an agent; `esc`, `enter`, `up`, `down`, `tab` also work.
- `agent wait --until needs-you` returns when an agent is asking for a person: read its screen
  and tell the user what it needs.
