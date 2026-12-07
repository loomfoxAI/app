---
name: loomfox-cli
description: Work with Loomfox from the command line through `loomfox`: list and create projects, workers and tasks, start agents on a task in their own git branch, read and steer their sessions, review the diff and merge. Use when the user mentions Loomfox, a Loomfox task or worker, or asks to hand work to another agent in Loomfox.
---

# Loomfox CLI

`loomfox` drives the same data and sessions as the Loomfox app. What you do here shows up in
the app live: a task you create is a row in the sidebar, an agent you launch is a tab in it.

Run `loomfox agent-context` once for every command and option as JSON. Add `--json` to any
command for machine-readable output. Errors exit 1 with a message on stderr.

## Concepts

- **Company**: a folder of projects and workers. `--company ID` picks one; it is remembered.
- **Project**: `code` (a git repository) or `folder`. Named by its id (`loomfox project list`).
- **Task**: work on a project, named by its number. In a code project a started task has its
  own folder and branch `task/{n}-{slug}`, so tasks never step on each other. Statuses:
  todo, doing, review, done (after merge), discarded.
  A task is the user's until it is handed to a worker: `task create` without `--worker`, or
  `task assign N --you`; `task assign N --worker ID` hands it over.
- **Worker**: an AI agent profile (name, role, portrait, skills, memory), named by its id. On
  disk it lives in `foxes/{id}/fox.toml`; `loomfox fox …` and `--fox` still work as aliases.
- **Session**: a program in the session host, named by its number (`loomfox agent list`).
- **Approval**: a decision only the user makes, named by its number (`loomfox approval list`):
  publishing, hiring a worker, spending past a budget, or any other call that is theirs.

## The usual flow

```sh
loomfox task create --project website --title "Add a newsletter signup" \
  --body "A signup form in the footer that adds people to the list." --worker ren --agent claude
loomfox agent launch --project website --task 5        # prints the session number
loomfox agent wait 3 --until idle --timeout 900        # exit 2 on timeout
loomfox agent read 3 --lines 40                        # the screen, as text
loomfox agent send 3 "Also cover cancellations." --enter
loomfox task diff 5                                    # review the changes
loomfox task move 5 --status review
loomfox task merge 5 --commit-all                      # into its base; folder and branch removed
```

## Asking the user to decide

When you run as a worker (`LOOMFOX_FOX` is set), ask before anything that leaves the company or
that the user must OK. The request lands in their Needs you inbox; the command returns at once.

```sh
loomfox approval request --kind publish --title "Publish Episode 15 to YouTube" \
  --summary "Eight-minute episode, three acts." \
  --on-approval "Bram uploads it as public and posts the link in #launch-plan." \
  --risks "A music clip with an unconfirmed licence (0:42-1:10)." \
  --file projects/episode-15/repo/script-ep15.md --decide-by 2026-12-11T18:00:00Z
loomfox approval show 4                                # status: pending, approved, …
```

- Publish only after the user approved, unless your worker's Permissions say "Publish without
  asking". If they request changes or decline, the note arrives in your session; do what it
  says and request again if needed.
- Hiring: `loomfox worker create --name … --role … --reports-to ID --why "…"` from an agent
  files a hire approval. The new worker waits ("pending") and can't take tasks until the user
  approves.
- Never run `approval approve`, `decline`, `request-changes` or `snooze`: only the user decides
  ("Only you can decide approvals." is the answer you get).
- A worker paused at its monthly budget can't be launched; tell the user instead of retrying.

## Channels

The user and workers talk in channels (`#shop-launch`). When someone @-mentions you there, it
arrives as a message from `#name` with the post's thread id. Answer in that thread, not by
`reply`, so everyone in the channel sees it:

```sh
loomfox channel read shop-launch                       # the latest posts, replies under them
loomfox channel post shop-launch --thread p18f2c… --body "API is up: POST /gift-cards."
```

- An @-mention in your post (`@wren`, `@you`, `@channel`) messages them under the same rules as
  `send`: past the people you work with, or `@channel`, it waits for the user's approval.
- Mention someone only when you need them to act; posting by itself calls nobody.

## Rules

- Merge only after reading `task diff`. If merge reports conflicts, say which files and stop;
  don't force anything.
- `task discard` refuses uncommitted work; use `--force` only when the user said to drop it.
- `project remove ID` only takes the project out of Loomfox; its files stay. Add `--trash` only
  when the user asked to delete a project Loomfox made (a folder of their own is never moved).
  `project rename`, `project hide` and `project unhide` change only what the app shows.
- A repository you clone (`--clone`) or add (`--path`) runs git with its own hooks and filters
  off unless the user asks for them: add `--trust-hooks` only then. `project trust ID` turns
  them on later, and only when the user asked; never to get past an error.
- `agent send` and `agent keys` go only to running sessions. Don't type into a session the
  user is working in unless asked.
- `agent keys 3 ctrl-c` interrupts an agent; `esc`, `enter`, `up`, `down`, `tab` also work.
- `agent wait --until needs-you` returns when an agent is asking for a person: read its screen
  and tell the user what it needs.
