# Security

Loomfox starts coding agents on your machine, so we take reports seriously.

## Reporting a vulnerability

Please report privately, not in a public issue:

- Use GitHub's **Report a vulnerability** button on the [Security tab](https://github.com/loomfoxAI/loomfox/security), or
- email **contact@loomfox.si** with "Security" in the subject.

Include what you found, how to reproduce it, and the version (`loomfox --version`). We'll confirm we got
it, keep you updated, and credit you in the fix unless you'd rather we didn't.

## What's in scope

Anything that lets an agent, a repository or another local user do more than you allowed, for example:

- an agent widening its own permissions, trusting a project, or approving its own requests;
- a cloned repository's content running without your consent;
- another local user reaching the session host;
- Loomfox writing to your agents' own settings (`~/.claude`, `~/.codex`) without asking.
