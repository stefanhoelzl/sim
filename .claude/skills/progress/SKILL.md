---
name: progress
description: Show the human where work stands - every milestone with its features and their status, or a topic or a backlog milestone of specs/backlog/. Use when the human types /progress, or asks "progress", "what is open", "where are we", or "what is left" in any workspace.
---

# progress

Read files directly and answer in a short Markdown overview. Add no opinion and guess nothing. The milestone and
backlog conventions are in [the process](../../../specs/process/README.md), "Concepts" and "Backlog".

## No argument: the milestones
A milestone file is a `specs/planned/<milestone>/README.md` whose first line starts with `# Milestone:`. For each, in
directory name order, show its title, its `Status:` line, and one line per row of its `## Features` table: the
feature's number, its title (the link text, or the cell's text up to its first colon), and its status (the last
cell). A milestone file without that table: say so, with its path.

## `topic <t>`
Find `## Topic: <t>` in `specs/backlog/*.md`. Show its backlog milestone, its `Depends on:` line, and its items with
any `(hold: <reason>)`. If no file has it, say that it is taken or merged.

## `milestone`: the backlog milestones of `specs/backlog/`
One line per file in `specs/backlog/` but `README.md`: the backlog milestone, its goal, its `Depends on:` line, and
how many topics and items are left.

## `milestone <m>`: a backlog milestone of `specs/backlog/`
Read `specs/backlog/<m>.md`. Show its goal and one line per topic, with its dependencies and item count.
