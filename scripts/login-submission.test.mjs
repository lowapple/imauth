import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const worker = readFileSync(new URL(
  "../crates/imauth-core/src/application/login/submission.js", import.meta.url,
), "utf8");

function storage(initial = {}) {
  const values = new Map(Object.entries(initial));
  return {
    getItem: (key) => values.has(key) ? values.get(key) : null,
    setItem: (key, value) => values.set(key, String(value)),
    removeItem: (key) => values.delete(key),
  };
}

function answerPage(sessionStorage, topFrame = true) {
  const window = { alert: () => { throw new Error("native alert"); } };
  window.top = topFrame ? window : {};
  vm.runInNewContext(worker, { window, sessionStorage });
  return window;
}

test("records the rejection alert on the first page after an automatic submission", () => {
  const session = storage({ "imauth-login-submitted": "1" });
  const window = answerPage(session);
  window.alert("가입된 회원아이디가 아니거나 비밀번호가 틀립니다.");
  assert.equal(session.getItem("imauth-login-rejected"), "가입된 회원아이디가 아니거나 비밀번호가 틀립니다.");
  assert.equal(session.getItem("imauth-login-submitted"), null);

  // Later pages are not the answer to that submission.
  assert.throws(() => answerPage(session).alert("x"), /native alert/);
});

test("keeps the native alert for user logins and frames", () => {
  assert.throws(() => answerPage(storage()).alert("x"), /native alert/);
  const session = storage({ "imauth-login-submitted": "1" });
  assert.throws(() => answerPage(session, false).alert("x"), /native alert/);
  assert.equal(session.getItem("imauth-login-submitted"), "1");
});
