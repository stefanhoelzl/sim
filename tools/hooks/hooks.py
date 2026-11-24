"""The Claude Code hooks of the repository, run as `./x hook <name>` (specs/planned/process-tooling/agents-and-map.md,
"Hooks"). Standard library only.

`stop` handles the `Stop` and `SubagentStop` input. On `SubagentStop` it blocks the stop once while a background task
the subagent started itself is running: its own transcript names the task's id as the value of a `"backgroundTaskId"`
field. `background_tasks` is scoped to the parent session, so the tasks of other agents are in it and stay out. On
`Stop` (the main session) it never blocks and lists the running shell tasks in a `systemMessage`.

Fail open: the hook decides only through JSON on stdout and always exits 0. Any error of its own lets the agent stop
and writes one line to stderr."""
import json, pathlib

PROG = "hook"
USAGE = "usage: ./x hook stop"
TASK_ID = "backgroundTaskId"


class HookError(Exception):
    """An input the hook can't read: the hook fails open on it."""


def entry(mapping, key, missing):
    """MAPPING[KEY]; a HookError saying MISSING when it has no KEY."""
    if key not in mapping:
        raise HookError(missing)
    return mapping[key]


def checked(value, kind, what):
    """VALUE when it is a KIND; else a HookError naming WHAT."""
    if not isinstance(value, kind):
        raise HookError(f"{what} is no {kind.__name__}")
    return value


def field(obj, key, kind):
    """The field KEY of the JSON object OBJ, a KIND."""
    return checked(entry(obj, key, f"no {key}"), kind, key)


def task_of(value):
    """A background task of the input: a JSON object with the string fields `id`, `type`, and `status`."""
    task = checked(value, dict, "a background task")
    for key in ("id", "type", "status"):
        field(task, key, str)
    return task


def describe(task):
    """One line naming the task's id, type, description, and command (a shell's only)."""
    return "- " + ", ".join(f"{key} {task[key]}" for key in ("id", "type", "description", "command") if key in task)


def running(tasks):
    return [t for t in tasks if t["status"] == "running"]


def named_ids(value):
    """Every value of a `backgroundTaskId` field in the JSON value VALUE, at any depth."""
    if isinstance(value, dict):
        for key, inner in value.items():
            if key == TASK_ID:
                yield inner
            else:
                yield from named_ids(inner)
    elif isinstance(value, list):
        for inner in value:
            yield from named_ids(inner)


def started_ids(transcript):
    """The ids of the background tasks the JSONL transcript at TRANSCRIPT started."""
    lines = pathlib.Path(transcript).read_text(encoding="utf-8").splitlines()
    return {task_id for line in lines for task_id in named_ids(json.loads(line))}


def subagent_stop(payload, tasks, active):
    """The decision on a subagent's stop: a block while a task of its own runs, unless it was blocked already."""
    transcript = field(payload, "agent_transcript_path", str)
    if active:
        return None
    started = started_ids(transcript)
    own = [t for t in running(tasks) if t["id"] in started]
    if not own:
        return None
    reason = ("Background tasks you started are still running. Stop each one (TaskStop) or wait for its end, "
              "then stop:\n" + "\n".join(describe(t) for t in own))
    return {"decision": "block", "reason": reason}


def main_stop(_payload, tasks, _active):
    """The note on the main session's stop: its running shell tasks, never a block."""
    shells = [t for t in running(tasks) if t["type"] == "shell"]
    if not shells:
        return None
    return {"systemMessage": "Background shell tasks still running:\n" + "\n".join(describe(t) for t in shells)}


STOPS = {"SubagentStop": subagent_stop, "Stop": main_stop}


def stop_output(stdin):
    """The JSON object `stop` writes for the hook input STDIN, or None for no decision."""
    payload = checked(json.loads(stdin), dict, "the input")
    event = field(payload, "hook_event_name", str)
    handler = entry(STOPS, event, f"not a stop event: {event}")
    active = field(payload, "stop_hook_active", bool)
    tasks = [task_of(t) for t in field(payload, "background_tasks", list)]
    return handler(payload, tasks, active)


def stop(stdin):
    """`(code, stdout, stderr)` of `stop` on the hook input STDIN; fails open."""
    try:
        decision = stop_output(stdin)
    except Exception as error:  # fail open (design "Hooks"): any error of its own lets the agent stop, on one line
        return 0, "", f"{PROG}: stop: no decision: {type(error).__name__}: {' '.join(str(error).split())}\n"
    return 0, "" if decision is None else json.dumps(decision) + "\n", ""


def run(argv, stdin):
    """`(code, stdout, stderr)` of `./x hook ARGV` with the hook input STDIN, a string."""
    if not argv:
        return 1, "", f"{PROG}: no hook given; {USAGE}\n"
    if argv != ["stop"]:
        return 1, "", f"{PROG}: unknown hook {' '.join(argv)!r}; {USAGE}\n"
    return stop(stdin)
