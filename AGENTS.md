# gpui-flow — Agent Guidance

## Pull request reviews

Use trunk-based development. Never commit directly to `main`. Branch from the
latest `main`, keep branches short-lived, keep each PR to one small change, and
use Conventional Commits.

Run an independent
[thermo-nuclear code quality review](.agents/skills/thermo-nuclear-code-quality-review/SKILL.md)
on each PR's final diff before merging. The skill is Cursor's guide, kept in
this repository under its MIT licence; this policy authorises agents to run the
pass without a separate request.

- **Independent reviewer:** the reviewer may be a different GitHub identity, or
  a fresh ephemeral sub-session or separate agent session operating under the
  same GitHub identity.
- **Explicit attestation:** record an explicit review attestation in the PR
  discussion that names the reviewed head commit (full SHA), the independent
  reviewer or ephemeral session (including agent/model when applicable), the
  findings, and how the PR resolved them.
- **Advisory reviews:** reviews (including `CHANGES_REQUESTED`) from other
  agents or reviewers are advisory and never block merging on GitHub.
- **Updating from `main`:** if `main` moves, `git fetch origin && git rebase
  origin/main`, then re-run checks. If the diff changed, rerun the independent
  quality review and post a fresh attestation for the new head before merging.
  If the diff did not change, record a short confirmation on the PR that the
  prior attestation still applies to the new head.
- **Documentation-only PRs:** changes limited to prose or docs-only assets do
  not require a thermo-nuclear review; record `N/A (documentation only)` in the
  PR. Changes to code, tests, build or CI configuration, or skill front matter
  are in scope.
- **Repository checks:** required repository checks still apply.
