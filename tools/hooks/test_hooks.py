"""The stop hook (feature 4, task 6; specs/planned/process-tooling/agents-and-map.md, "Hooks" and decision D3).

The interface these tests fix, built against by the implementer:

`tools/hooks/hooks.py`, standard library only:
- `run(argv, stdin)`: `argv` the arguments after `./x hook` (here `["stop"]`), `stdin` the hook's JSON input as a
  string; returns `(code, stdout, stderr)`, the exit code and the two output texts.
- `stop` handles Claude Code's `Stop` and `SubagentStop` input (`hook_event_name`, `stop_hook_active`,
  `background_tasks`: a list of `{id, type, status, description, command}`, `command` for shells only; on
  `SubagentStop` also `agent_id`, `agent_type`, `agent_transcript_path`, a JSONL file). `background_tasks` is scoped
  to the parent session, so a subagent's input also lists the tasks of agents running beside it.
  - `SubagentStop`: the tasks with status `running` whose `id` the subagent's own transcript names as the value of a
    `"backgroundTaskId"` field block the stop: stdout is one JSON object `{"decision": "block", "reason": ...}`, the
    reason naming each such task's id, type, description, and command; exit 0, nothing on stderr. A task whose id
    the transcript names only elsewhere (in text, in a tool input), a task of another agent, and a task not
    running don't count; with none left, stdout is empty. With `stop_hook_active` true it never blocks.
  - `Stop` (the main session): it never blocks; the running tasks of type `shell` are listed in one JSON object
    `{"systemMessage": ...}`; with none, stdout is empty.
  - Fail open: the code is always 0 and never 2. Any error of its own (unparsable JSON, a missing field, a missing or
    unreadable transcript, an input of the wrong shape) gives no decision on stdout and one line on stderr,
    prefixed with the command name (`hook`).

`./x hook stop` runs it with the real stdin; `./x hook` with an unknown or missing subcommand is a one-line error on
stderr, prefixed with `hook`, exit 1.

The transcripts are fixture copies of a real subagent transcript (testdata/: the lines that start a background
task and its tool result, personal data replaced), copied into a temporary directory.
"""
import importlib, json, pathlib, shutil, subprocess, tempfile, unittest

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
X = ROOT / "x"
TESTDATA = HERE / "testdata"
# The fixture started a task with `run_in_background`; the other fixture's command moved there after its timeout.
STARTED = ("subagent-transcript.jsonl", "bfixture1")
TIMED_OUT = ("subagent-transcript-timeout.jsonl", "bfixture2")


def task(id, status="running", type="shell", description="Wait in the background", command="sleep 600"):
    t = {"id": id, "type": type, "status": status, "description": description}
    if type == "shell":
        t["command"] = command
    return t


class Base(unittest.TestCase):
    def setUp(self):
        self.hooks = importlib.import_module("hooks")
        self.tmp = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)

    def transcript(self, *fixtures, extra=()):
        """A transcript in the temporary directory: the fixtures' lines, then the EXTRA objects as lines."""
        path = self.tmp / "agent.jsonl"
        text = "".join((TESTDATA / name).read_text() for name in fixtures)
        path.write_text(text + "".join(json.dumps(o) + "\n" for o in extra))
        return path

    def subagent_stop(self, tasks, transcript, active=False):
        return {"session_id": "00000000-0000-4000-8000-000000000000", "transcript_path": str(self.tmp / "main.jsonl"),
                "cwd": str(self.tmp), "permission_mode": "default", "hook_event_name": "SubagentStop",
                "stop_hook_active": active, "background_tasks": tasks, "agent_id": "a0000000000000001",
                "agent_type": "implementer", "agent_transcript_path": str(transcript)}

    def main_stop(self, tasks, active=False):
        return {"session_id": "00000000-0000-4000-8000-000000000000", "transcript_path": str(self.tmp / "main.jsonl"),
                "cwd": str(self.tmp), "permission_mode": "default", "hook_event_name": "Stop",
                "stop_hook_active": active, "background_tasks": tasks}

    def run_stop(self, payload):
        text = payload if isinstance(payload, str) else json.dumps(payload)
        code, out, err = self.hooks.run(["stop"], text)
        self.assertEqual(code, 0, err)
        return out, err

    def blocked(self, out):
        """The reason of a block on stdout, or None when stdout holds no block."""
        if not out.strip():
            return None
        decision = json.loads(out)
        self.assertIsInstance(decision, dict)
        return decision["reason"] if decision.get("decision") == "block" else None

    def assert_passes(self, out):
        self.assertIsNone(self.blocked(out), out)


class SubagentStopTest(Base):
    def test_a_running_task_the_transcript_started_blocks_the_stop(self):
        out, err = self.run_stop(self.subagent_stop([task(STARTED[1])], self.transcript(STARTED[0])))
        self.assertIsNotNone(self.blocked(out))
        self.assertEqual(err, "")

    def test_stdout_of_a_block_is_one_json_object(self):
        out, _ = self.run_stop(self.subagent_stop([task(STARTED[1])], self.transcript(STARTED[0])))
        self.assertEqual(json.loads(out)["decision"], "block")

    def test_a_command_moved_to_the_background_after_its_timeout_blocks_the_stop(self):
        t = task(TIMED_OUT[1], description="Build the project", command="make build")
        out, _ = self.run_stop(self.subagent_stop([t], self.transcript(TIMED_OUT[0])))
        self.assertIsNotNone(self.blocked(out))

    def test_the_reason_names_id_type_description_and_command(self):
        t = task(STARTED[1], description="Run the long check", command="./x gate --tier task")
        reason = self.blocked(self.run_stop(self.subagent_stop([t], self.transcript(STARTED[0])))[0])
        for word in (STARTED[1], "shell", "Run the long check", "./x gate --tier task"):
            self.assertIn(word, reason)

    def test_the_reason_names_every_running_task_of_the_agent(self):
        tasks = [task(STARTED[1], command="sleep 600"), task(TIMED_OUT[1], command="make build")]
        transcript = self.transcript(STARTED[0], TIMED_OUT[0])
        reason = self.blocked(self.run_stop(self.subagent_stop(tasks, transcript))[0])
        for word in (STARTED[1], "sleep 600", TIMED_OUT[1], "make build"):
            self.assertIn(word, reason)

    def test_a_task_of_another_agent_is_ignored(self):
        tasks = [task("bother0001", command="./x gate --tier feature")]
        out, err = self.run_stop(self.subagent_stop(tasks, self.transcript(STARTED[0])))
        self.assertEqual(out.strip(), "")
        self.assertEqual(err, "")

    def test_the_reason_leaves_out_the_tasks_of_other_agents(self):
        tasks = [task(STARTED[1]), task("bother0001", description="Someone else's gate", command="./x gate --other")]
        reason = self.blocked(self.run_stop(self.subagent_stop(tasks, self.transcript(STARTED[0])))[0])
        self.assertIn(STARTED[1], reason)
        for word in ("bother0001", "Someone else's gate", "./x gate --other"):
            self.assertNotIn(word, reason)

    def test_an_own_task_that_is_not_running_is_ignored(self):
        for status in ("completed", "failed", "killed"):
            with self.subTest(status=status):
                out, err = self.run_stop(self.subagent_stop([task(STARTED[1], status=status)],
                                                            self.transcript(STARTED[0])))
                self.assertEqual(out.strip(), "")
                self.assertEqual(err, "")

    def test_no_background_tasks_leave_stdout_empty(self):
        out, err = self.run_stop(self.subagent_stop([], self.transcript(STARTED[0])))
        self.assertEqual(out.strip(), "")
        self.assertEqual(err, "")

    def test_an_id_named_outside_a_background_task_id_field_is_ignored(self):
        # the agent read another task's output and wrote its id in text: neither starts a task of its own
        other = "bother0001"
        extra = [{"type": "assistant", "isSidechain": True, "message": {"role": "assistant", "content": [
                     {"type": "text", "text": f"Task {other} is the lead's gate."},
                     {"type": "tool_use", "id": "toolu_0000000000000000000009", "name": "TaskOutput",
                      "input": {"task_id": other}}]}},
                 {"type": "user", "isSidechain": True, "message": {"role": "user", "content": [
                     {"tool_use_id": "toolu_0000000000000000000009", "type": "tool_result",
                      "content": f"Command running in background with ID: {other}."}]},
                  "toolUseResult": {"task_id": other, "status": "running"}}]
        out, _ = self.run_stop(self.subagent_stop([task(other)], self.transcript(STARTED[0], extra=extra)))
        self.assertEqual(out.strip(), "")

    def test_with_stop_hook_active_it_never_blocks(self):
        out, _ = self.run_stop(self.subagent_stop([task(STARTED[1])], self.transcript(STARTED[0]), active=True))
        self.assert_passes(out)


class MainStopTest(Base):
    def test_running_shell_tasks_are_listed_in_a_system_message(self):
        tasks = [task("bshell0001", description="Run the gate", command="./x gate --tier task"),
                 task("bshell0002", description="Watch the log", command="tail -f log")]
        out, err = self.run_stop(self.main_stop(tasks))
        message = json.loads(out)["systemMessage"]
        for word in ("bshell0001", "./x gate --tier task", "bshell0002", "tail -f log"):
            self.assertIn(word, message)
        self.assertEqual(err, "")

    def test_it_never_blocks(self):
        for active in (False, True):
            with self.subTest(stop_hook_active=active):
                out, _ = self.run_stop(self.main_stop([task("bshell0001")], active=active))
                self.assert_passes(out)

    def test_running_subagents_alone_leave_stdout_empty(self):
        tasks = [task("a0000000000000009", type="subagent", description="Implement task 6")]
        out, err = self.run_stop(self.main_stop(tasks))
        self.assertEqual(out.strip(), "")
        self.assertEqual(err, "")

    def test_other_tasks_stay_out_of_the_message(self):
        tasks = [task("bshell0001"), task("a0000000000000009", type="subagent", description="Implement task 6"),
                 task("bshell0003", status="completed", description="An earlier build", command="make old")]
        message = json.loads(self.run_stop(self.main_stop(tasks))[0])["systemMessage"]
        self.assertIn("bshell0001", message)
        for word in ("a0000000000000009", "Implement task 6", "bshell0003", "make old"):
            self.assertNotIn(word, message)

    def test_no_running_shell_task_leaves_stdout_empty(self):
        out, err = self.run_stop(self.main_stop([task("bshell0003", status="completed")]))
        self.assertEqual(out.strip(), "")
        self.assertEqual(err, "")


class FailOpenTest(Base):
    def assert_fails_open(self, payload):
        out, err = self.run_stop(payload)
        self.assert_passes(out)
        self.assertRegex(err, r"\Ahook[^\n]*\n?\Z")
        self.assertTrue(err.strip())

    def test_unparsable_json_fails_open(self):
        self.assert_fails_open('{"hook_event_name": "SubagentStop", ')

    def test_empty_input_fails_open(self):
        self.assert_fails_open("")

    def test_input_that_is_no_object_fails_open(self):
        self.assert_fails_open("[1, 2]")

    def test_a_missing_event_name_fails_open(self):
        payload = self.subagent_stop([task(STARTED[1])], self.transcript(STARTED[0]))
        del payload["hook_event_name"]
        self.assert_fails_open(payload)

    def test_a_missing_transcript_path_fails_open(self):
        payload = self.subagent_stop([task(STARTED[1])], self.transcript(STARTED[0]))
        del payload["agent_transcript_path"]
        self.assert_fails_open(payload)

    def test_a_missing_background_tasks_field_fails_open(self):
        payload = self.subagent_stop([], self.transcript(STARTED[0]))
        del payload["background_tasks"]
        self.assert_fails_open(payload)

    def test_a_task_without_its_id_fails_open(self):
        bad = task(STARTED[1])
        del bad["id"]
        self.assert_fails_open(self.subagent_stop([bad], self.transcript(STARTED[0])))

    def test_background_tasks_of_the_wrong_shape_fail_open(self):
        self.assert_fails_open(self.subagent_stop("bfixture1", self.transcript(STARTED[0])))

    def test_a_missing_transcript_file_fails_open(self):
        self.assert_fails_open(self.subagent_stop([task(STARTED[1])], self.tmp / "gone.jsonl"))

    def test_an_unreadable_transcript_fails_open(self):
        directory = self.tmp / "a-directory.jsonl"
        directory.mkdir()
        self.assert_fails_open(self.subagent_stop([task(STARTED[1])], directory))


class CommandTest(unittest.TestCase):
    """`./x hook`, the real command, run on the repository's `x` with a timeout."""

    def setUp(self):
        self.tmp = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)

    def x_hook(self, *args, stdin=""):
        return subprocess.run([str(X), "hook", *args], input=stdin, cwd=self.tmp, capture_output=True, text=True,
                              timeout=120)

    def test_hook_stop_blocks_a_subagent_with_a_running_task_of_its_own(self):
        transcript = self.tmp / "agent.jsonl"
        shutil.copyfile(TESTDATA / STARTED[0], transcript)
        payload = {"session_id": "00000000-0000-4000-8000-000000000000", "hook_event_name": "SubagentStop",
                   "stop_hook_active": False, "background_tasks": [task(STARTED[1])], "agent_id": "a0000000000000001",
                   "agent_type": "implementer", "agent_transcript_path": str(transcript)}
        r = self.x_hook("stop", stdin=json.dumps(payload))
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(json.loads(r.stdout)["decision"], "block")
        self.assertIn(STARTED[1], json.loads(r.stdout)["reason"])

    def test_hook_stop_fails_open_on_unparsable_input(self):
        r = self.x_hook("stop", stdin="not json")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout.strip(), "")
        self.assertRegex(r.stderr, r"\Ahook[^\n]*\n?\Z")

    def test_an_unknown_subcommand_is_a_one_line_error(self):
        r = self.x_hook("nope", stdin="{}")
        self.assertEqual(r.returncode, 1)
        self.assertRegex(r.stderr, r"\Ahook[^\n]*\n?\Z")
        self.assertIn("nope", r.stderr)
        self.assertEqual(r.stdout, "")

    def test_a_missing_subcommand_is_a_one_line_error(self):
        r = self.x_hook(stdin="{}")
        self.assertEqual(r.returncode, 1)
        self.assertRegex(r.stderr, r"\Ahook[^\n]*\n?\Z")
        self.assertEqual(r.stdout, "")


if __name__ == "__main__":
    unittest.main()
