# Third-party notices

## Orca

Some of Loomfox's behaviour follows Orca (https://github.com/stablyai/orca), read at commit
`eafe2491`. Loomfox's code is written anew in Rust; the parts below follow Orca's logic closely
enough that we credit them here.

| Loomfox | Follows Orca's |
|---|---|
| `app/src/file_drop.rs`: what a terminal gets when files are dropped on it (shell quoting, raw image paths, separators) | `terminal-drop-path-writer.ts`, `image-path-paste.ts`, `shell-path-quoting.ts` |
| `app/src/panes.rs`: drop zones for splitting a pane (the outer fifth of each edge) | tab-group drop zones |
| `app/src/pan_zoom.rs`: image pan and zoom (fit scale, zoom limits relative to the fit, zoom about the cursor, wheel pinch factor, byte sizes) | `src/shared/document-preview/pan-zoom-view.ts`, `src/renderer/src/components/editor/viewer-viewport/image-viewer-zoom.ts`, `use-pan-zoom-wheel.ts` |
| `app/src/commands.rs`: quick commands kept per project, run in a new titled terminal tab | quick commands |
| `app/src/shell/onboarding.rs`: the first-run flow (one step at a time with progress marks, "Set up later", Escape asking "Skip setup?" / "No, keep going", ⌘↵ to continue, finishing once), and marking people who used the app before setup existed as set up | `src/renderer/src/components/onboarding/` (`OnboardingFlow`, `OnboardingFooter`, `OnboardingSkipConfirmationDialog`, `should-show-onboarding.ts`), `onboarding-normalization.ts` |
| `crates/loomfox-core/src/setup.rs`: linking the CLI from the bundle (refusing anything that isn't its own link), and reading the login shell's PATH between markers with a timeout | `src/main/cli/installation/cli-command-installation.ts`, `src/main/startup/shell-environment/hydrate-shell-path.ts` |
| `crates/loomfox-core/src/agent_skill.rs`: which skills folder each agent reads, and replacing only copies Loomfox wrote (by hash) | `src/shared/skills/installation/skill-install-providers.ts`, `src/shared/skills/bundled/bundled-skill-plan.ts` |
| `crates/loomfox-agents/src/catalog.rs` (`docs_url`): each agent's install docs | `homepageUrl` in `src/renderer/src/lib/agent-catalog/` |

```
MIT License

Copyright (c) 2026 Lovecast Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
