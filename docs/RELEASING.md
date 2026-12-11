# Release notes

Every GitHub release gets notes in the same layout, so people who update can see in a few seconds
what changed for them. Draft the notes with `scripts/release-notes.py`, then write the top half by
hand.

```sh
scripts/release-notes.py v0.1.1 --version 0.1.2 > notes.md   # commits since v0.1.1, up to origin/main
gh release create v0.1.2 target/dist/* -F notes.md --title "Loomfox 0.1.2"
```

The script writes the downloads, *Recent releases* and *What's Changed*, and puts a `TODO` line
in each part that has to be written by hand. Search for `TODO` before you publish.

## The layout

1. **Headline**: `## <two or three biggest changes, in plain words> ✨`.
2. **Intro**: one or two sentences for someone deciding whether to update. If the previous release,
   a few hours earlier, had the big change, lead with it: `🔀 **Big one from vX, earlier today: …**`.
3. **New in this release**: one bullet per change the user can notice, biggest first:
   `- 🏢 **Name, as the user sees it:** what it does and where to find it.` One emoji per bullet, for
   the area.
4. **Downloads**: the assets for each platform, how to open them, and the checksum line.
5. **Recent releases**: the last two releases, each with three items.
6. **Bug fixes & performance**: one bullet per area (`**Git safety:**`, `**Windows:**`, …), the fixes as
   one sentence each.
7. **Coming soon**: only what is really being built.
8. `---`, then **What's Changed**: every commit, grouped by area, each group with a one-line
   italic summary, each commit linked and naming who made it (GitHub handles, so their avatars
   show under the release). Then **Contributors**: everyone who made or co-wrote a commit, with
   their count. Then the *Full Changelog* compare link.

## Words

- Write for the person using the app, not for the code: say what they can do now and where, not
  which module changed. "Click a project and you get its page", not "add `Page::Project`".
- Use the words the app uses: **bots** (the staff a company hires), **agents** (Claude Code,
  Codex, …), **Companies**, **Code** and **Market** for the three modes.
- No claims the release doesn't back: if something works on Mac and Linux only, say so.

## Groups

The groups in *What's Changed* are set in `GROUPS` at the top of `scripts/release-notes.py`: each one
matches a commit by its subject or by the files it changed, and a commit goes in the first group
that matches. If a commit lands in the wrong group, move its line by hand, or change the rule if it
will happen again.
