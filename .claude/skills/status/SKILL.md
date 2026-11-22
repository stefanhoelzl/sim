---
name: status
description: Show the human where work stands - this workspace's plan, a topic, or a milestone from ops/backlog/. Use when the human types /status, or asks "status", "what is open", "where are we", or "what is left" in any workspace.
---

# status

Read files directly and answer in a short Markdown overview. Add no opinion.

## No argument: this workspace
Read `plan.md` in the session scratchpad. Show:
- the topic;
- the checkpoint headings with their tick boxes or, in a topic with no checkpoints, the lines for implementation and last
  review, not the parts;
- open decisions;
- whether the plan is missing, and if so, that the workspace is still in design.

## `topic <t>`
Find `## Topic: <t>` in `ops/backlog/*.md`. Show its milestone, its `Depends on:` line, and its items with any
`(hold: <reason>)`. If no file has it, say that it is taken or merged.

## `milestone`
One line per file in `ops/backlog/`: the milestone, its goal, its `Depends on:` line, and how many topics and items are
left.

## `milestone <m>`
Read `ops/backlog/<m>.md`. Show its goal and one line per topic, with its dependencies and item count.
