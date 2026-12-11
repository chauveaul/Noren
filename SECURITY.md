# Security

## Supported versions

The latest release and the latest release candidate get security fixes. noren updates through
Homebrew (`brew upgrade --cask noren`) or the nix flake; `noren check-update` tells you if
you're behind.

## Reporting a vulnerability

Please don't open a public issue. Use GitHub's private reporting instead: the **Security** tab
of [chauveaul/Noren](https://github.com/chauveaul/Noren/security) → **Report a
vulnerability**. You'll get an answer within a week, and a fix or a plan within 30 days.
Reports are credited in the release notes unless you'd rather not.

Useful in a report: the noren version (`noren --version`), macOS version, what an attacker
needs (local user, write access to a file, a malicious script output…), and steps to
reproduce.

## Scope

What noren trusts and why is in [docs/security.md](docs/security.md). In short: your config,
its includes, your scripts and cffi plugins run as you by design (noren refuses ones other
users can write), and noren listens on nothing but a socket only you can open. Issues in
those boundaries are in scope; "a config I wrote runs the command I wrote" is not.
