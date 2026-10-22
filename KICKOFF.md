# Starting the build in Claude Code

1. Unzip this folder somewhere, for example `~/code/moshpit`. Open a terminal there and run `git init`.
2. Install Node 20 or newer and pnpm (`npm i -g pnpm`).
3. Run `claude` in that folder and paste the prompt below.

---

**First prompt to paste:**

> Read CLAUDE.md, then docs/SPEC.md, docs/ARCHITECTURE.md and docs/ROADMAP.md. Open prototype/moshpit.html and read through every effect so you understand the reference behaviour.
>
> Before writing any code, give me a short plan for milestone M0: the repo scaffold, how the Playwright golden-image harness will drive the prototype, and the order you'll port the effects in. List any questions or spec conflicts you find. Wait for my OK, then build M0. Stop at the end of M0 and show me the checklist and test results.

---

**For each later milestone:**

> Continue with milestone M<n> from docs/ROADMAP.md. Plan first, wait for my OK, then build. Stop at the end of the milestone with the checklist ticked, tests passing, and a CHANGELOG entry.

**Tips**
- Keep each session to one milestone. Start a fresh session for the next one; CLAUDE.md carries the context.
- Commit at the end of every milestone, so you can roll back if a later one goes sideways.
- If you change your mind about a feature, edit SPEC.md first, then tell Claude Code what changed.
