"""Offline controls for both languages and all arms of the v2 task."""

from unittest.mock import patch

import pytest

from replay_v2 import final_answer, load_task

RUST = {
    "root_file": "lib/src/net/client.rs",
    "root_symbol": "lib::net::client::Client::open",
    "cause_code": "wrong-order",
}


@pytest.fixture(scope="module")
def task(tmp_path_factory):
    bundle = tmp_path_factory.mktemp("task")
    (bundle / "v2_tasks.json").write_text('{"samples": [], "meta": {}}')
    return load_task(bundle)


def test_replay_uses_retry_even_after_a_blank_initial_answer(task):
    request = {"contents": [{"role": "CONTENT_ROLE_ASSISTANT", "parts": [{"text": '{"final":{"rule_key":"id"}}'}]}]}
    run = {
        "conversations": [
            {"id": "session"},
            {"id": "engram-routed|memory|memory-01-initial", "requests": []},
            {"id": "engram-routed|memory|memory-01|retry-second", "requests": [request]},
        ],
        "assertions": [{"expectation": "parse_ok=True"}],
    }
    assert final_answer(task, run) == ("engram-routed", "memory", "memory-01", {"rule_key": "id"}, True)


@pytest.mark.parametrize(
    "symbol",
    [
        "lib.net.client.Client.open",
        "lib.src.net.client.Client.open",
        "lib::src::net::client::Client::open",
        RUST["root_symbol"],
    ],
)
def test_rust_symbol_forms(task, symbol):
    answer = {**RUST, "root_symbol": symbol}
    for truth, prediction in ((RUST, answer), (answer, RUST)):
        score, detail = task.score_rootcause({"gt": truth}, prediction)
        assert score == 1 and detail["norm_sym"]
        assert detail["symbol"] == (symbol == RUST["root_symbol"])


@pytest.mark.parametrize(
    "change",
    [
        {"root_symbol": "Client.open"},
        {"root_symbol": "other.net.client.Client.open"},
        {"root_symbol": "lib.net.src.client.Client.open"},
        {"root_symbol": "lib.src.src.net.client.Client.open"},
        {"root_symbol": "lib.net.client.Other.open"},
        {"root_symbol": "lib.net.client.Client.Open"},
        {"root_symbol": "lib.net.client.Client.open_extra"},
        {"root_file": "other/src/net/client.rs"},
        {"root_file": "../lib/src/net/client.rs"},
        {"root_file": "/lib/src/net/client.rs"},
        {"cause_code": "wrong-default"},
    ],
)
def test_wrong_root_is_never_credited(task, change):
    assert task.score_rootcause({"gt": RUST}, {**RUST, **change})[0] == 0


def test_physical_src_only(task):
    matches = task.root_symbol_matches
    assert not matches("lib.src.net.run", "lib.net.run", "lib/net.rs")
    assert not matches("lib.src.net.run", "lib.net.run", "lib/src/other.rs")
    assert not matches("lib.src.net.run", "lib.net.run", "lib/src/net.py")
    assert matches("lib.src.src.net.run", "lib.src.net.run", "lib/src/src/net.rs")
    assert not matches("lib.src.net.run", "lib.net.run", "lib/src/src/net.rs")
    assert matches("src.lib.net.run", "lib.net.run", "src/lib/net.py")
    assert not matches("lib::net::run", "lib.net.run", "src/lib/net.py")


def test_reuse_requires_call_to_alias_from_expected_module(task):
    row = {"gt": {"expected_call": "helper", "reused_symbol": "src.package.good.helper"}}
    answer = {"reused_symbol": "src.package.good.helper"}
    call = "\ndef run():\n    return renamed()\n"
    assert task.score_reuse(row, {**answer, "code": "from package.good import helper as renamed" + call})[0] == 1
    assert task.score_reuse(row, {**answer, "code": "from package.bad import helper as renamed" + call})[0] == 0
    assert task.score_reuse(row, {**answer, "code": "from package.good import helper as renamed"})[0] == 0
    assert task.score_reuse(row, {"reused_symbol": "src.package.bad.helper", "code": "from package.good import helper as renamed" + call})[0] == 0
    assert task.score_reuse(row, {**answer, "code": "def helper():\n    return 1\ndef run():\n    return helper()\n"})[0] == 0
    assert task.score_reuse(row, {**answer, "code": "async def helper():\n    return 1\ndef run():\n    return helper()\n"})[0] == 0


def test_reuse_text_rejects_wrong_symbol_and_local_fn(task):
    row = {"gt": {"expected_call": "parse_arg", "reused_symbol": "clap::parse_arg"}}
    assert task.score_reuse_text(row, {"reused_symbol": "clap::parse_arg", "code": "parse_arg(x)"})[0] == 1
    assert task.score_reuse_text(row, {"reused_symbol": "other::parse_arg", "code": "parse_arg(x)"})[0] == 0
    assert task.score_reuse_text(row, {"reused_symbol": "clap::parse_arg", "code": "fn parse_arg() {} parse_arg()"})[0] == 0


def test_zero_tool_call_skips_forced_turn(task):
    from contextlib import nullcontext
    from unittest.mock import Mock

    row = {"sample_id": "s1", "arm": "engram-routed", "category": "impact", "question": "q", "gt": {"affected_files": ["a.py"], "affected_tests": []}}
    llm = Mock()
    llm.prompt = Mock(return_value='{"final": {"affected_files": ["a.py"], "affected_tests": []}}')
    fake_kbench = Mock(
        chats=Mock(new=lambda _: nullcontext()),
        assertions=Mock(assert_true=Mock()),
    )
    with (
        patch.dict(
            task.engram_eval_v2.__globals__,
            ROWS=[row],
            MAX_TURNS=1,
            kbench=fake_kbench,
            materialize_workspace=lambda *_: (task.BUNDLE_DIR, task.BUNDLE_DIR / "g"),
        ),
        patch("shutil.rmtree"),
    ):
        score = task.engram_eval_v2(llm, "s1", "engram-routed")
    assert score == 0.0
    assert llm.prompt.call_count == 1
    assert "exhausted=False" in fake_kbench.assertions.assert_true.call_args.kwargs["expectation"]


@pytest.mark.parametrize("arm", ["baseline-fs", "engram-routed", "engram-unrouted"])
def test_public_prompt_contracts(task, arm):
    def prompt(category):
        row = {"question": "Inspect this.", "category": category}
        safe = task.build_initial_prompt(row, arm)
        assert safe == task.build_initial_prompt({**row, "gt": RUST, "mutation": RUST}, arm)
        return safe

    assert "including tests" in prompt("impact")
    assert "top-level tests/" in prompt("impact")
    assert "import and call" in prompt("reuse")
    assert "including any prefix" in prompt("memory")
    assert ("eg_search" in prompt("reuse")) == (arm != "baseline-fs")
    assert len(task.EG_TOOLS_DOC) + len(task.ROUTING_DOC) <= 750
    with patch.dict(task.BUNDLE_DOC["meta"], reuse_scoring="text"):
        assert "Rust" in prompt("reuse") and "python" not in prompt("reuse").lower()
        assert ".py" not in task.output_schema_hint("rootcause")
        assert "Return JSON only" not in task.clean_question("Write code. Return JSON only: {}")
