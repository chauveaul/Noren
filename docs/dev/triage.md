# Triage (NORE-530)

Once a week during the beta, and whenever a release-blocker lands.

```sh
# Everything new since last time, and anything nobody answered.
gh issue list --repo chauveaul/Noren --search "is:open no:label" --limit 50
gh issue list --repo chauveaul/Noren --search "is:open comments:0 created:>=$(date -v-7d +%F)"
```

Unanswered questions: https://github.com/chauveaul/Noren/discussions?discussions_q=is%3Aunanswered

For each issue:

1. **Reproduce** with the reporter's `noren doctor` output and config. Can't: label
   `needs-repro` and ask for what's missing.
2. **Classify:** `bug`, `parity` (waybar does it differently: check docs/parity.md first),
   `enhancement`, `docs`, `question` (move to Discussions).
3. **Prioritize:** `release-blocker` if it crashes, loses config, breaks a common config or a
   permission flow; otherwise leave it for planning.
4. **Track:** create the NORE task in OctopusMap and put its key in the issue, so the fix's
   commit closes the loop.

Close with a comment that says what happened (fixed in, duplicate of, works as documented
because …). Labels: `bug`, `parity`, `enhancement`, `docs`, `needs-repro`, `release-blocker`,
`good first issue`.
