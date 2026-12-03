# Agent workflow, vocabulary, and issue tracking

This document defines how agents consume domain specifications and manage GitHub issues for `hewel/jellypilot`.

## Read domain vocabulary and end-state specifications first

Before designing or editing a feature, read [the domain glossary](../../GLOSSARY.md) and the end-state specification for the area you plan to change.

- Architecture and workspace boundaries live in [the architecture overview](../architecture.md).
- Visual tokens and widget rules live in [the design system specification](../design-system.md).
- Authentication, Home, Library Browser, Personal Lists, Saved Filters, Detail, and UI Language live in [the browsing and accounts specification](../specs/browsing-and-accounts.md).
- Playback Backends, Vulkan presentation, Background Residency, PiP, Seek Preview, Viewing Queue, Intro Skipper, MPRIS, and Diagnostics live in [the playback and engine specification](../specs/playback-and-engine.md).
- Living-room PC TV presentation lives in [the TV mode specification](../specs/tv-mode.md).
- Native Android behavior lives in [the Android client specification](../specs/android.md).

Use the exact canonical terms from `GLOSSARY.md` in code, test names, docs, and issue titles. Do not drift to synonyms listed under Avoid. If a change alters an accepted behavior in an end-state specification, call out the conflict explicitly and update the specification in the same change.

## Use `gh` for GitHub issues

Issues and feature proposals for `hewel/jellypilot` live in GitHub Issues. Run the `gh` CLI inside the repository clone so it infers the target repository from `git remote -v`.

- Create an issue with `gh issue create --title "..." --body "..."`, passing multi-line bodies through a heredoc.
- Read one issue and its comments with `gh issue view <number> --comments`.
- List open issues with `gh issue list --state open --json number,title,body,labels,comments`, filtering by `--label` or `--state` as needed.
- Comment on an issue with `gh issue comment <number> --body "..."`.
- Add or remove labels with `gh issue edit <number> --add-label "..."` and `--remove-label "..."`.
- Close an issue with `gh issue close <number> --comment "..."`.

## Apply canonical triage labels

Use only these five triage labels when categorizing issues.

| Label | Meaning |
|---|---|
| `needs-triage` | Maintainer has not evaluated the issue yet |
| `needs-info` | Maintainer is waiting on the reporter for details |
| `ready-for-agent` | Specification is complete and ready for autonomous agent work |
| `ready-for-human` | Task requires human implementation or human acceptance |
| `wontfix` | Issue will not be worked on |
