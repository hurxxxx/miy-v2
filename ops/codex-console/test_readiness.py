"""Tests for readiness diagnosis: classification, private evidence, automatic recovery and repair turns."""

import asyncio
import json
import stat
import tempfile
import time
import unittest
import uuid
from pathlib import Path
from unittest.mock import AsyncMock, Mock, patch

import readiness
from delivery import cli, grant_lookup
from native import Failure, RpcRejected
from readiness import REPAIR_CYCLES, Host, classify, evidence, marked, repair_prompt, scrub
from runtime import Console, check_mcp_tool
from sandbox import Linux

THREAD = str(uuid.uuid4())
ACTIONS = dict.fromkeys(("read", "build", "dev_session", "deploy"), True)
SECRET = "miy_access_" + "a" * 40


def project_failure(code, **error):
    """A typed failure of the project CLI, as delivery.cli raises it."""
    return marked(Failure(code), origin="project", detail={"exit": 7, "error": {"code": code, **error}, "stderr": ""})


def reply(value, **extra):
    return {"content": [{"text": json.dumps(value)}], **extra}


class Readiness(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.owner, self.room, self.instance = (str(uuid.uuid4()) for _ in range(3))
        allow = self.root / "allow.json"
        allow.write_text(json.dumps([self.owner]))
        self.c = Console({
            "allowlist": str(allow), "local_owner": self.owner, "tools": self.root, "data": self.root / "data",
            "portal": "https://portal.invalid", "origin": "https://codex.invalid", "dev_origin": "https://dev.invalid",
        })
        self.addCleanup(self.c.db.close)
        self.c.db.execute(
            "INSERT INTO room(id,owner,app,app_key,app_instance,app_owner,name,status,thread) VALUES(?,?,'test','test',?,?,'test','idle',?)",
            (self.room, self.owner, self.instance, self.owner, THREAD))
        patcher = patch("runtime.RETRY_DELAY", 0)
        patcher.start()
        self.addCleanup(patcher.stop)

    def ready_mocks(self, *, project=None, mcp=None):
        """A console whose steps all pass unless a side effect says otherwise."""
        c = self.c
        c.delivery.verify = AsyncMock()
        c.execution_grant = AsyncMock()
        c.delivery.project = AsyncMock(side_effect=project, return_value={})
        rpc = AsyncMock()
        context = {"target": {"appInstanceId": self.instance, "environment": "dev"}, "actions": ACTIONS}
        passing = [reply({}), reply({"platformBundleVersion": "0.17.2"}), reply(context)]
        rpc.call.side_effect = [{"account": {"type": "chatgpt"}}, *(mcp if mcp is not None else passing)]
        c.session = AsyncMock(return_value=rpc)
        c.thread = AsyncMock(return_value=THREAD)
        c.close = AsyncMock()
        return rpc, passing

    async def check(self):
        await self.c.dispatch(self.owner, "prepare", {"room": self.room})
        await self.c.tasks[self.room]
        return await self.c.events(self.owner, self.room, {})

    def records(self):
        return [dict(r) for r in self.c.db.execute("SELECT step,kind,code,detail FROM room_check WHERE room=? ORDER BY id", (self.room,))]

    def test_classification_decides_who_can_resolve_a_failure(self):
        doctor = lambda *failed: marked(Failure("diagnostic_failed"), origin="project", detail={"error": {
            "code": "diagnostic_failed", "details": {"checks": [
                {"id": "git", "required": True, "status": "pass"},
                *({"id": name, "required": True, "status": "fail"} for name in failed)]}}})
        for error, step, expected in (
            (TimeoutError(), "harness", ("transient", "timeout")),
            (OSError(28, "full"), "harness", ("operator", "disk_full")),
            (KeyError("credential"), "codex_session", ("platform", "unexpected_keyerror")),
            (Failure("MIY 서버 응답 실패", 502), "component_sync", ("transient", "service_unavailable")),
            (Failure("network_timeout"), "component_sync", ("transient", "network_timeout")),
            (Failure("Codex 연결이 종료됐습니다. 대화를 다시 열어 주세요."), "codex_session", ("transient", "codex_connection_closed")),
            (RpcRejected("Codex 요청 실패 (-32600)"), "thread", ("platform", "codex_request_rejected")),
            (marked(Failure("session_expired_or_revoked"), origin="personal"), "miy_connection", ("reapprove", "session_expired_or_revoked")),
            (marked(Failure("delegation_expired_or_revoked"), origin="project"), "component_sync", ("delegation", "delegation_expired_or_revoked")),
            (marked(Failure("forbidden"), origin="project"), "component_sync", ("denied", "forbidden")),
            (project_failure("app_api_contract_invalid"), "harness", ("project", "app_api_contract_invalid")),
            # The same code outside a project step, or without the CLI's typed error, is not repairable.
            (project_failure("app_api_contract_invalid"), "dev_grant", ("platform", "app_api_contract_invalid")),
            (Failure("app_api_contract_invalid"), "harness", ("platform", "app_api_contract_invalid")),
            (doctor("projectGuidance", "projectMcpProcess"), "doctor", ("project", "diagnostic_failed")),
            (doctor("projectGuidance", "cargo"), "doctor", ("operator", "toolchain_unavailable")),
            (doctor("authentication"), "doctor", ("platform", "diagnostic_failed")),
            (marked(Failure("MIY CLI 실행 실패"), detail={"exit": 125, "stderr": "docker: Error response from daemon"}), "harness", ("operator", "runner_unavailable")),
            (marked(Failure("MIY CLI 실행 실패"), detail={"exit": 1, "stderr": "write /x: no space left on device"}), "harness", ("operator", "disk_full")),
            (marked(Failure("MIY CLI 실행 실패"), detail={"exit": 1, "stderr": "panicked"}), "harness", ("platform", "cli_output_invalid")),
            (Failure("알 수 없는 오류"), "project_mcp", ("platform", "unclassified")),
        ):
            with self.subTest(error=str(error), step=step):
                self.assertEqual(classify(error, step), expected)
        self.assertEqual(set(readiness.REMEDY), {"transient", "delegation", "reapprove", "subscription", "project", "operator", "denied", "platform"})

    def test_evidence_is_bounded_and_scrubbed(self):
        text = scrub(f'Bearer abcdefghijklmnop {SECRET} "refreshToken": "zzzzzzzzzzzz" eyJhbGciOiJ9abc.eyJzdWIiOiJ9abc.sig12345 kept')
        for secret in ("abcdefghijklmnop", SECRET, "zzzzzzzzzzzz", "eyJhbGciOiJ9abc"):
            self.assertNotIn(secret, text)
        self.assertIn("kept", text)
        record = evidence(marked(Failure("code"), detail={"exit": 9, "stderr": "e" * 9000 + SECRET,
                                                         "error": {"code": "code", "message": "m" * 20000}}))
        self.assertEqual(record["exit"], 9)
        self.assertLess(len(json.dumps(record)), 12500)
        self.assertNotIn(SECRET, json.dumps(record))
        timeout = TimeoutError()
        timeout.stderr = b"still starting"
        self.assertEqual(evidence(timeout)["stderr"], "still starting")

    async def test_cli_failure_shows_only_its_code_and_keeps_typed_error_and_stderr(self):
        script = self.root / "fake-cli"
        script.write_text("#!/bin/sh\nif [ \"$1\" = typed ]; then echo '{\"ok\":false,\"error\":{\"code\":\"app_api_contract_invalid\","
                          "\"message\":\"openapi.yaml: PRIVATE-PATH\",\"retryable\":false,\"details\":{\"file\":\"openapi.yaml\"}}}';"
                          " echo warning >&2; exit 7; fi\necho 'docker: Error response from daemon: No such image' >&2; exit 125\n")
        script.chmod(script.stat().st_mode | stat.S_IXUSR)
        with self.assertRaises(Failure) as typed:
            await cli([script, "typed"])
        self.assertEqual(str(typed.exception), "app_api_contract_invalid")
        self.assertEqual(typed.exception.detail["error"]["details"], {"file": "openapi.yaml"})
        self.assertEqual((typed.exception.detail["exit"], typed.exception.detail["stderr"]), (7, "warning\n"))
        with self.assertRaises(Failure) as untyped:
            await cli([script])
        self.assertEqual(str(untyped.exception), "MIY CLI 실행 실패")
        self.assertEqual(classify(untyped.exception, "harness"), ("operator", "runner_unavailable"))
        self.assertIn("No such image", evidence(untyped.exception)["stderr"])

        async def unavailable():
            raise typed.exception.__class__("network_timeout")
        with self.assertRaises(Failure) as lookup:
            await grant_lookup(unavailable)
        self.assertEqual(classify(lookup.exception, "dev_grant"), ("transient", "network_timeout"))

    async def test_project_failure_is_recorded_privately_and_offers_repair(self):
        self.ready_mocks(project=[{}, project_failure("app_api_contract_invalid", message="openapi.yaml: PRIVATE-PATH " + SECRET)])
        state = await self.check()
        self.assertEqual(state["setupError"], "하네스 검사 단계에서 실패했습니다. app_api_contract_invalid")
        self.assertEqual(state["events"][-1]["body"], {"level": "error", "text": state["setupError"]})
        result = state["setupResult"]
        self.assertEqual({k: result[k] for k in ("level", "step", "kind", "code", "remedy", "cyclesLeft")}, {
            "level": "error", "step": "harness", "kind": "project", "code": "app_api_contract_invalid",
            "remedy": "repair", "cyclesLeft": REPAIR_CYCLES})
        self.assertNotIn("PRIVATE-PATH", json.dumps(state, ensure_ascii=False))
        [record] = self.records()
        self.assertEqual((record["step"], record["kind"], record["code"]), ("harness", "project", "app_api_contract_invalid"))
        self.assertIn("PRIVATE-PATH", record["detail"])
        self.assertNotIn(SECRET, record["detail"])
        # The workspace was usable before and stays usable for the repair.
        self.assertEqual(state["status"], "idle")
        self.c.session.assert_not_awaited()

    async def test_unknown_fault_is_recorded_and_reportable_without_its_text(self):
        self.ready_mocks(project=[EOFError("PRIVATE native detail")])
        state = await self.check()
        self.assertEqual(state["setupError"], "작업을 완료하지 못했습니다.")
        result = state["setupResult"]
        self.assertEqual((result["step"], result["kind"], result["code"], result["remedy"]),
                         ("component_sync", "platform", "unexpected_eoferror", "report"))
        [record] = self.records()
        self.assertNotIn("PRIVATE", record["detail"])
        self.assertEqual(state["status"], "configured")

    async def test_only_the_latest_twenty_records_are_kept(self):
        for _ in range(23):
            self.c.diagnose(self.room, Failure("x"), "harness")
        self.assertEqual(len(self.records()), 20)

    async def test_temporary_step_fault_is_retried_once(self):
        self.ready_mocks(project=[Failure("network_timeout"), {}, {}, {}])
        state = await self.check()
        self.assertEqual((state["setupError"], state["setupResult"]["level"], state["status"]), (None, "success", "idle"))
        self.assertEqual(self.c.delivery.project.await_count, 4)
        self.assertEqual(self.records(), [])
        self.ready_mocks(project=[TimeoutError(), TimeoutError()])
        state = await self.check()
        self.assertEqual(self.c.delivery.project.await_count, 2)
        self.assertEqual((state["setupResult"]["kind"], state["setupResult"]["remedy"], state["status"]), ("transient", "retry", "idle"))
        self.assertIn("컴포넌트 동기화 단계에서 실패했습니다.", state["setupError"])

    async def test_rejected_delegation_is_renewed_and_the_step_repeated(self):
        self.ready_mocks(project=[marked(Failure("delegation_expired_or_revoked"), origin="project"), {}, {}, {}])
        state = await self.check()
        self.assertEqual(state["setupResult"]["level"], "success")
        self.assertEqual(self.c.execution_grant.await_count, 2)
        self.c.close.assert_awaited_once_with(self.room)
        # A failure that does not concern the delegation or the network is never repeated.
        self.ready_mocks(project=[marked(Failure("forbidden"), origin="project")])
        state = await self.check()
        self.assertEqual((self.c.delivery.project.await_count, self.c.execution_grant.await_count), (1, 1))
        self.assertEqual((state["setupResult"]["kind"], state["status"]), ("denied", "configured"))

    async def test_mcp_delegation_fault_restarts_the_session_once(self):
        rejected = reply({"error": {"code": "delegation_expired_or_revoked", "message": "PRIVATE"}}, isError=True)
        rpc, passing = self.ready_mocks(mcp=[rejected])
        fresh = AsyncMock()
        fresh.call.side_effect = passing
        self.c.session.side_effect = [rpc, fresh]
        state = await self.check()
        self.assertEqual(state["setupResult"]["level"], "success")
        self.assertEqual(self.c.session.await_count, 2)
        self.c.close.assert_awaited_once_with(self.room)
        self.assertEqual(fresh.verified_workspace, (THREAD, False))
        # Still rejected after the restart: the user is told, and nothing else is tried.
        rpc, _ = self.ready_mocks(mcp=[rejected])
        fresh = AsyncMock()
        fresh.call.side_effect = [rejected]
        self.c.session.side_effect = [rpc, fresh]
        state = await self.check()
        self.assertEqual(self.c.session.await_count, 2)
        self.assertIn("get_cli_help 호출 실패 (delegation_expired_or_revoked)", state["setupError"])
        self.assertEqual((state["setupResult"]["kind"], state["setupResult"]["remedy"]), ("delegation", "retry"))
        self.assertEqual(state["status"], "configured")
        self.assertNotIn("PRIVATE", json.dumps(state))

    async def test_mcp_faults_are_marked_for_recovery_or_repair(self):
        rpc = AsyncMock()
        for effect, expected in (
            (TimeoutError(), ("transient", "mcp_timeout")),
            (Failure("Codex 연결이 종료됐습니다. 대화를 다시 열어 주세요."), ("transient", "codex_connection_closed")),
            (RpcRejected("Codex 요청 실패 (-32000)"), ("project", "mcp_unavailable")),
            ([{"content": []}], ("project", "mcp_invalid_reply")),
            ([reply({"error": {"code": "forbidden"}}, isError=True)], ("denied", "forbidden")),
            ([reply({"error": {"code": "network_timeout"}}, isError=True)], ("transient", "network_timeout")),
            ([reply({"error": {"code": "something_new"}}, isError=True)], ("platform", "something_new")),
        ):
            rpc.call.side_effect = effect
            with self.subTest(expected=expected), self.assertRaises(Failure) as error:
                await check_mcp_tool(rpc, THREAD, "get_contract", {})
            self.assertEqual(classify(error.exception, "project_mcp"), expected)

    async def test_repair_state_opens_the_conversation_and_writes_the_instruction(self):
        c = self.c
        data = {"room": self.room, "text": "준비 검사 오류를 수정해 주세요.", "mode": "execute", "attachmentIds": [],
                "expectedThread": None, "expectedTurn": None}
        c.db.execute("UPDATE room SET status='configured',thread=NULL WHERE id=?", (self.room,))
        with self.assertRaisesRegex(Failure, "프로젝트 연결 확인을 먼저"):
            await c.dispatch(self.owner, "send", {**data, "nonce": str(uuid.uuid4())})
        with self.assertRaisesRegex(Failure, "프로젝트 연결 확인을 먼저"):
            await c.dispatch(self.owner, "send", {**data, "nonce": str(uuid.uuid4()), "repair": True})
        self.ready_mocks(project=[{}, project_failure("app_api_contract_invalid", message="openapi.yaml is missing", details={"file": "openapi.yaml"})])
        state = await self.check()
        self.assertEqual((state["status"], state["thread"], state["setupResult"]["remedy"]), ("configured", None, "repair"))

        rpc = AsyncMock()
        rpc.verified_workspace = None
        rpc.planning = False
        rpc.models = [{"id": "m", "model": "m", "default": True, "efforts": []}]
        rpc.call.return_value = {"turn": {"id": "turn-repair"}}
        c.session = AsyncMock(return_value=rpc)

        async def thread(owner, row, rpc, *, repair=False):
            self.assertTrue(repair)
            c.db.execute("UPDATE room SET thread=? WHERE id=?", (THREAD, self.room))
            return THREAD
        c.thread = thread
        c.verify_workspace = AsyncMock()
        for bad in ({"mode": "plan"}, {"planRevisionId": 1}):
            with self.subTest(bad=bad), self.assertRaises(Failure):
                await c.dispatch(self.owner, "send", {**data, **bad, "nonce": str(uuid.uuid4()), "repair": True})
        await c.dispatch(self.owner, "send", {**data, "nonce": str(uuid.uuid4()), "repair": True})
        self.assertEqual(c.verify_workspace.await_args.kwargs, {"planning": False, "repair": True})
        method, params = rpc.call.await_args.args
        self.assertEqual(method, "turn/start")
        sent = params["input"][0]["text"]
        self.assertIn("'하네스 검사' 단계가 실패했습니다 (코드 app_api_contract_invalid)", sent)
        self.assertIn("miy app check --harness-only", sent)
        self.assertIn("openapi.yaml is missing", sent)
        self.assertIn("권한이나 자격증명은 바꾸지 말고", sent)
        shown = (await c.events(self.owner, self.room, {}))["events"][-1]["body"]
        self.assertEqual(shown["text"], sent)
        self.assertEqual(c.room(self.owner, self.room)["turn"], "turn-repair")
        # A repair is its own turn: it is not added to one that is already running.
        c.db.execute("UPDATE room SET status='running' WHERE id=?", (self.room,))
        with self.assertRaisesRegex(Failure, "현재 실행이 끝난 뒤 수정을"):
            await c.dispatch(self.owner, "send", {**data, "expectedThread": THREAD, "expectedTurn": "turn-repair",
                                                  "nonce": str(uuid.uuid4()), "repair": True})

    async def test_repair_turn_compares_permissions_through_the_platform_cli(self):
        c = self.c
        row = c.room(self.owner, self.room)
        context = {"target": {"appInstanceId": self.instance, "environment": "dev"}, "actions": ACTIONS}
        c.delivery.project_context = AsyncMock(return_value=context)
        rpc = AsyncMock()
        rpc.verified_workspace = None
        broken = RpcRejected("Codex 요청 실패 (-32000)")
        rpc.call.side_effect = broken
        # Outside a repair, a broken project MCP still blocks the turn.
        with self.assertRaisesRegex(Failure, "get_contract 호출 실패"):
            await c.verify_workspace(row, rpc, THREAD, planning=False)
        c.delivery.project_context.assert_not_awaited()
        await c.verify_workspace(row, rpc, THREAD, planning=False, repair=True)
        c.delivery.project_context.assert_awaited_once_with(self.room, self.instance, planning=False)
        self.assertIsNone(rpc.verified_workspace)
        # The fallback applies the same comparison: another app, environment or missing action is refused.
        for wrong in ({"target": {"appInstanceId": str(uuid.uuid4()), "environment": "dev"}, "actions": ACTIONS},
                      {"target": {"appInstanceId": self.instance, "environment": "prod"}, "actions": ACTIONS},
                      {"target": context["target"], "actions": {**ACTIONS, "deploy": False}}):
            c.delivery.project_context.return_value = wrong
            with self.subTest(wrong=wrong), self.assertRaises(Failure) as denied:
                await c.verify_workspace(row, rpc, THREAD, planning=False, repair=True)
            self.assertEqual(classify(denied.exception)[0], "denied")
        # A rejected credential, a mismatch reported by MCP or an unknown reply never falls back.
        c.delivery.project_context = AsyncMock(return_value=context)
        for effect in ([reply({"error": {"code": "delegation_expired_or_revoked"}}, isError=True)],
                       [reply({"error": {"code": "forbidden"}}, isError=True)],
                       [reply({"platformBundleVersion": ""})],
                       [reply({"platformBundleVersion": "1"}), reply({"target": {"appInstanceId": self.instance, "environment": "prod"}})]):
            rpc.call.side_effect = effect
            with self.subTest(effect=effect), self.assertRaises(Failure):
                await c.verify_workspace(row, rpc, THREAD, planning=False, repair=True)
        c.delivery.project_context.assert_not_awaited()
        c.delivery.project_context.side_effect = marked(Failure("delegation_expired_or_revoked"), origin="project")
        rpc.call.side_effect = broken
        with self.assertRaisesRegex(Failure, "delegation_expired_or_revoked"):
            await c.verify_workspace(row, rpc, THREAD, planning=False, repair=True)

    async def test_completed_repair_turn_rechecks_a_bounded_number_of_times(self):
        c = self.c
        failing = lambda: [{}, project_failure("app_api_contract_invalid")]
        self.ready_mocks(project=failing())
        await self.check()
        checks = []
        original = c.background
        c.background = lambda owner, room, kind: checks.append(kind) or original(owner, room, kind)
        for cycle in range(1, REPAIR_CYCLES + 2):
            c.db.execute("UPDATE room SET turn='t',status='running' WHERE id=?", (self.room,))
            self.ready_mocks(project=failing())
            c.on_notice(self.owner, self.room, "turn/completed", {"threadId": THREAD, "turn": {"id": "t", "status": "completed"}})
            if cycle <= REPAIR_CYCLES:
                await c.tasks[self.room]
                state = await c.events(self.owner, self.room, {})
                self.assertEqual((state["setupResult"]["cycles"], state["setupResult"]["cyclesLeft"]), (cycle, REPAIR_CYCLES - cycle))
        self.assertEqual(checks, ["prepare"] * REPAIR_CYCLES)
        # An interrupted turn, or a workspace that is not being repaired, is not checked again.
        self.ready_mocks()
        await self.check()
        c.db.execute("UPDATE room SET turn='t',status='running' WHERE id=?", (self.room,))
        c.on_notice(self.owner, self.room, "turn/completed", {"threadId": THREAD, "turn": {"id": "t", "status": "completed"}})
        self.assertEqual(checks, ["prepare"] * (REPAIR_CYCLES + 1))
        self.assertNotIn(self.room, c.tasks)

    async def test_repair_that_fixes_the_project_clears_the_failure(self):
        c = self.c
        self.ready_mocks(project=[{}, project_failure("app_api_contract_invalid")])
        await self.check()
        self.ready_mocks()
        c.db.execute("UPDATE room SET turn='t',status='running' WHERE id=?", (self.room,))
        c.on_notice(self.owner, self.room, "turn/completed", {"threadId": THREAD, "turn": {"id": "t", "status": "completed"}})
        await c.tasks[self.room]
        state = await c.events(self.owner, self.room, {})
        self.assertEqual((state["setupError"], state["setupResult"]["level"], state["status"]), (None, "success", "idle"))
        self.assertIsNone(c.repairing(c.room(self.owner, self.room)))
        self.assertNotIn("remedy", state["setupResult"])

    async def test_report_keeps_one_outbox_id_after_lost_acknowledgement(self):
        c = self.c
        with self.assertRaisesRegex(Failure, "신고할 준비 검사 오류가 없습니다"):
            await c.dispatch(self.owner, "reportCheck", {"room": self.room})
        self.ready_mocks(mcp=[reply({"error": {"code": "something_new", "message": "private-project-file " + SECRET}}, isError=True)])
        await self.check()
        report = str(uuid.uuid4())
        c.delivery.report_cli = AsyncMock(side_effect=[report, Failure("report_queued"), report])
        with self.assertRaises(Failure) as failed:
            await c.dispatch(self.owner, "reportCheck", {"room": self.room})
        self.assertEqual(failed.exception.status, 503)
        self.assertNotIn("reportId", (await c.events(self.owner, self.room, {}))["setupResult"])
        self.assertEqual(await c.dispatch(self.owner, "reportCheck", {"room": self.room}), {"id": report})
        self.assertEqual(await c.dispatch(self.owner, "reportCheck", {"room": self.room}), {"id": report})
        saved, first, second = c.delivery.report_cli.await_args_list
        self.assertEqual(saved.args, ("send", "--save-only", "--server", c.delivery.portal, "--message-file", "-"))
        text = saved.kwargs["stdin"].decode()
        for expected in ("step: project_mcp", self.room, self.instance, "private-project-file"):
            self.assertIn(expected, text)
        self.assertNotIn(SECRET, text)
        self.assertLessEqual(len(text), 32000)
        self.assertEqual(first.args, ("retry", report))
        self.assertEqual(second, first)
        self.assertEqual((await c.events(self.owner, self.room, {}))["setupResult"]["reportId"], report)

    async def test_reporting_keeps_a_newer_background_check_result(self):
        c = self.c
        c.conclude(self.room, "old", "error", {"kind": "platform", "code": "old"})
        report = str(uuid.uuid4())

        async def report_cli(action, *args, **kwargs):
            if action == "send":
                c.conclude(self.room, "new", "error", {"kind": "platform", "code": "new"})
            return report

        c.delivery.report_cli = report_cli
        self.assertEqual(await c.dispatch(self.owner, "reportCheck", {"room": self.room}), {"id": report})
        current = c.check_state(c.room(self.owner, self.room))
        self.assertEqual(current["code"], "new")
        self.assertNotIn("reportId", current)
        self.assertNotIn("pendingReportId", current)

    async def test_report_runs_the_cli_without_a_credential_store(self):
        report = str(uuid.uuid4())
        with patch("delivery.cli", new_callable=AsyncMock, return_value={"id": report}) as run:
            self.assertEqual(await self.c.delivery.report_cli("retry", report), report)
        argv, options = run.await_args.args[0], run.await_args.kwargs
        self.assertEqual(argv[1:], ["--output", "json", "--no-input", "report", "retry", report])
        self.assertTrue(options["env"]["MIY_CONFIG_DIR"].startswith(str(self.root / "data" / "reports")))
        self.assertFalse((self.root / "data" / "operators").exists())

    async def test_missing_workspace_credential_renews_existing_grant(self):
        c = self.c
        c.db.execute("UPDATE room SET grant_id=? WHERE id=?", (str(uuid.uuid4()), self.room))
        c.delivery.project_identity = AsyncMock(side_effect=marked(Failure("login_required"), origin="project"))
        c.delivery.grant = AsyncMock()
        await c.execution_grant(self.owner, self.room)
        c.delivery.grant.assert_awaited_once_with(self.owner, self.room, "test", instance=self.instance)

    async def test_invalid_workspace_lock_offers_repair(self):
        c = self.c
        c.delivery.verify = AsyncMock()
        c.execution_grant = AsyncMock()
        project = c.linux.root / "rooms" / self.room / "project"
        project.mkdir(parents=True, exist_ok=True)
        for contents in (None, "{", "[]", "{}", '{"bundleVersion":1}'):
            if contents is not None:
                (project / "miy.bundle.json").write_text(contents)
            result = (await self.check())["setupResult"]
            self.assertEqual((result["step"], result["code"], result["remedy"]),
                             ("component_sync", "project_bundle_invalid", "repair"))

    def test_portal_probe_requires_the_capabilities_document(self):
        from io import BytesIO
        from urllib.error import HTTPError
        host = self.c.host
        url = self.c.cfg["portal"] + "/api/v1/capabilities"
        with patch("urllib.request.urlopen", side_effect=HTTPError(url, 404, "Not Found", {}, None)):
            self.assertFalse(host.portal())
        for body, expected in ((b"<html>login</html>", False), (b"{}", False),
                               (b'{"cliContractVersion":1,"features":["auth.delegations.v1"]}', True)):
            reply = BytesIO(body)
            reply.status = 200
            reply.geturl = lambda: url
            with patch("urllib.request.urlopen", return_value=reply):
                self.assertEqual(host.portal(), expected)

    async def test_host_preflight_names_issues_without_detail_and_reaches_the_diagnosis(self):
        c = self.c
        tools, archives = self.root / "tools", self.root / "archives"
        tools.mkdir()
        archives.mkdir()
        (tools / "miy").write_text("")
        (tools / "miy").chmod(0o700)
        (archives / "index.json").write_text('{"0.17.2":{}}')
        exits = {"run": 0, "version": 0, "image": 0, "network": 0}
        runs = []

        async def command(*args, timeout=15):
            if args[:2] == ("docker", "run"):
                runs.append(args)
                return exits["run"]
            return exits["version" if "version" in args else args[1]]
        expiry = AsyncMock(return_value=time.time() + 3600 * 5)
        cfg = {**c.cfg, "tools": tools, "toolchain": "/opt/rust", "node": "/opt/node"}
        host = Host(cfg, expiry, Linux(cfg))
        host.command = command
        host.portal = lambda: True

        async def issues(**changed):
            exits.update(changed)
            host.stale()
            state = await host.refresh()
            return state["state"], [i["id"] for i in state["issues"]]
        self.assertEqual(await issues(), ("warn", ["codex_auth"]))
        self.assertIn("5시간", host.summary()["issues"][0]["text"])
        self.assertIsNone(host.blocking())
        # The probe is a workspace runner: same isolation, read-only tool mounts, and a test of each tool.
        [run] = runs
        for expected in ("--read-only", "--cap-drop=ALL", "miy-codex-isolated", f"type=bind,src={tools},dst=/tools,readonly",
                         "type=bind,src=/opt/rust,dst=/tools/rust,readonly", "type=bind,src=/opt/node,dst=/tools/node,readonly"):
            self.assertIn(expected, run)
        self.assertEqual(run[-3:-1], ("sh", "-c"))
        self.assertEqual(run[-1], "test -x /tools/miy && test -x /tools/codex && test -x /tools/rust/bin/cargo && test -x /tools/node/bin/node")
        # Within the interval the cached state is returned.
        exits["run"] = 125
        self.assertEqual((await host.refresh())["state"], "warn")
        self.assertEqual(len(runs), 1)
        expiry.return_value = time.time() - 1
        self.assertEqual(await issues(image=1), ("fail", ["runner_image", "codex_auth"]))
        self.assertEqual(host.blocking()["id"], "runner_image")
        for issue in host.summary()["issues"]:
            self.assertNotRegex(issue["text"], r"[/@]|" + self.owner)
        expiry.side_effect = Failure("서버 Codex 계정의 인증과 이메일을 확인해 주세요.")
        self.assertEqual(await issues(version=None), ("fail", ["runner_engine", "codex_auth"]))
        expiry.side_effect = None
        expiry.return_value = time.time() + 86400 * 3
        self.assertEqual(await issues(version=0, image=0, network=1), ("fail", ["runner_network"]))
        # A tool missing inside the runner, and a runner that does not start for a reason the engine cannot name.
        self.assertEqual(await issues(network=0, run=1), ("fail", ["tools"]))
        self.assertEqual(await issues(run=125), ("fail", ["runner_start"]))
        self.assertEqual(await issues(run=None), ("fail", ["runner_start"]))
        (tools / "miy").chmod(0o600)
        (archives / "index.json").write_text("[]")
        Path(cfg["allowlist"]).write_text("{}")
        host.portal = lambda: False
        self.assertEqual(await issues(run=0), ("fail", ["host_cli", "cli_catalog", "allowlist", "portal"]))
        (tools / "miy").chmod(0o700)
        Path(cfg["allowlist"]).write_text(json.dumps([self.owner]))
        with patch("readiness.shutil.disk_usage", return_value=Mock(free=2 << 30)):
            self.assertEqual(await issues(), ("fail", ["cli_catalog", "disk", "portal"]))
            self.assertEqual([i["level"] for i in host.summary()["issues"]], ["fail", "warn", "fail"])
        # A failing host turns an otherwise unexplained runner fault into an operator matter.
        c.host = host
        self.assertEqual((await c.dispatch(self.owner, "home", {}))["host"]["state"], "fail")
        self.assertEqual(c.diagnose(self.room, Failure("MIY CLI 실행 실패"), "harness")["remedy"], "operator")
        self.assertEqual(c.diagnose(self.room, project_failure("app_api_contract_invalid"), "harness")["remedy"], "repair")
        self.assertEqual(c.diagnose(self.room, Failure("MIY CLI 실행 실패"), "miy_connection")["remedy"], "report")

    async def test_setup_continues_into_the_check_only_when_nothing_needs_the_user(self):
        c = self.c
        c.db.execute("UPDATE room SET status='setup_failed' WHERE id=?", (self.room,))
        c.setup_project = AsyncMock(side_effect=lambda owner, rid: c.status(rid, "configured"))
        c.ready = AsyncMock()
        for connection, expected in (("reauth", 0), ("connected", 1)):
            c.delivery.connection = AsyncMock(return_value=connection)
            c.db.execute("UPDATE room SET status='setup_failed' WHERE id=?", (self.room,))
            await c.dispatch(self.owner, "retrySetup", {"room": self.room})
            await c.tasks[self.room]
            self.assertEqual(c.ready.await_count, expected)
        c.setup_project = AsyncMock(side_effect=lambda owner, rid: c.status(rid, "registration_pending"))
        c.db.execute("UPDATE room SET status='setup_failed' WHERE id=?", (self.room,))
        await c.dispatch(self.owner, "retrySetup", {"room": self.room})
        await c.tasks[self.room]
        self.assertEqual(c.ready.await_count, 1)

    async def test_unreadable_project_guide_blocks_a_normal_turn_but_not_its_repair(self):
        c = self.c
        rpc = AsyncMock()
        rpc.loaded_thread = None
        rpc.call.return_value = {"thread": {"id": THREAD}}
        row = c.room(self.owner, self.room)
        with self.assertRaises(Failure) as missing:
            await c.thread(self.owner, row, rpc)
        self.assertEqual(classify(missing.exception, "thread"), ("project", "project_guide_unreadable"))
        self.assertEqual(await c.thread(self.owner, row, rpc, repair=True), THREAD)
        self.assertIn("miy app setup", rpc.call.await_args.args[1]["developerInstructions"])

    def test_repair_instruction_names_the_step_and_bounds_the_evidence(self):
        text = repair_prompt({"step": "project_mcp", "label": "프로젝트 MCP 확인", "code": "mcp_unavailable"},
                             {"error": json.dumps({"code": "x", "message": "y" * 20000})})
        self.assertIn("miy doctor --for develop", text)
        self.assertIn("miy app setup", text)
        self.assertLess(len(text), 8000)
        self.assertNotIn("검사가 남긴 오류", repair_prompt({"step": "harness", "label": "하네스 검사", "code": "x"}, None))


if __name__ == "__main__":
    unittest.main()
