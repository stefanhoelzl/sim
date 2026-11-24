---
name: status
description: Show the human where work stands - every milestone of the rebuild with its features, their plans' task counts, and the tasks of a feature in progress; or a topic or a backlog milestone of specs/backlog/. Use when the human types /status, or asks "status", "what is open", "where are we", or "what is left" in any workspace.
---

# status

Read files directly and answer in a short Markdown overview. Add no opinion. The plan convention this skill reads is
in [the process](../../../specs/process/README.md), "The plan's form".

## No argument: the milestones
For each milestone file `specs/planned/rebuild/milestone-*.md`, in file name order, show its title (the `# ` line)
and then one line per feature, in the order of its `### <n>. <title>` headings:
- the feature's number and title;
- its plan: the path a `Plan:` line under the feature's heading names, or "no plan yet" when there is none;
- the plan's state, from its second line: `State: not started`, `State: in progress`, or `State: done`;
- the number of tasks of the plan: the `- [ ] Task <n>: <title>` and `- [x] Task <n>: <title>` lines at the start
  of its section `## Tasks`, and how many of them are done (`[x]`).

Below a feature whose plan is in progress, list its tasks, one line each with its number and title, the done ones
marked. A plan without the `State:` line or the task lines gets "plan not in the convention" with its path; guess
nothing.

## `topic <t>`
Find `## Topic: <t>` in `specs/backlog/*.md`. Show its backlog milestone, its `Depends on:` line, and its items with
any `(hold: <reason>)`. If no file has it, say that it is taken or merged.

## `milestone`: the backlog milestones of `specs/backlog/`
One line per milestone file in `specs/backlog/` (every file but `README.md`): the backlog milestone, its goal, its
`Depends on:` line, and how many topics and items are left.

## `milestone <m>`: a backlog milestone of `specs/backlog/`
Read `specs/backlog/<m>.md`. Show its goal and one line per topic, with its dependencies and item count.
