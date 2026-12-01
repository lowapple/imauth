import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const worker = readFileSync(new URL(
  "../crates/imauth-core/src/application/login/bitwarden.js", import.meta.url,
), "utf8");
const loginUrl = "https://www.instagram.com/accounts/login/";

function otpPage({ action = loginUrl, multiple = false, captcha = false } = {}) {
  class HTMLInputElement {
    get value() { return this.currentValue; }
    set value(value) { this.currentValue = value; }
    dispatchEvent() {}
    getClientRects() { return [{}]; }
  }

  let submits = 0;
  const button = {
    type: "submit",
    getClientRects: () => [{}],
    hasAttribute: () => false,
    click: () => submits++,
  };
  const input = new HTMLInputElement();
  input.form = {
    method: "post",
    action,
    querySelector: () => null,
    querySelectorAll: () => [button],
  };
  const top = {};
  top.top = top;
  const context = {
    URL,
    HTMLInputElement,
    Event: class {},
    window: top,
    location: new URL("https://www.instagram.com/accounts/login/two_factor"),
    document: {
      querySelector: () => captcha ? {} : null,
      querySelectorAll: () => multiple ? [input, new HTMLInputElement()] : [input],
    },
    setTimeout: (fn) => fn(),
  };
  return {
    run: (settings) => vm.runInNewContext(worker, context)({ loginUrl, ...settings }),
    value: () => input.value,
    submits: () => submits,
  };
}

test("submits a code through a recognized same-origin OTP form", () => {
  const page = otpPage();
  assert.equal(page.run({ mode: "inspect" }), "otp");
  assert.equal(page.run({ mode: "otp", code: "018429" }), "submitted");
  assert.equal(page.value(), "018429");
  assert.equal(page.submits(), 1);
});

test("leaves cross-origin, ambiguous, and CAPTCHA forms untouched", () => {
  for (const options of [{ action: "https://example.test" }, { multiple: true }, { captcha: true }]) {
    const page = otpPage(options);
    assert.equal(page.run({ mode: "otp", code: "018429" }), "waiting");
    assert.equal(page.value(), undefined);
    assert.equal(page.submits(), 0);
  }
});

function cineastePage(url, { form = true, captcha = false, rejected = null } = {}) {
  class HTMLInputElement {
    get value() { return this.currentValue; }
    set value(value) { this.currentValue = value; }
    dispatchEvent() {}
    getClientRects() { return [{}]; }
  }
  let submits = 0;
  const button = { type: "submit", getClientRects: () => [{}], hasAttribute: () => false, click: () => submits++ };
  const formElement = {
    method: "post",
    action: "https://cineaste.co.kr/bbs/login_check.php",
    querySelectorAll: () => [button],
  };
  const username = new HTMLInputElement();
  const password = new HTMLInputElement();
  password.type = "password";
  username.form = formElement;
  password.form = formElement;
  const values = new Map(rejected === null ? [] : [["imauth-login-rejected", rejected]]);
  const sessionStorage = {
    getItem: (key) => values.has(key) ? values.get(key) : null,
    setItem: (key, value) => values.set(key, value),
    removeItem: (key) => values.delete(key),
  };
  const top = {};
  top.top = top;
  const context = {
    URL,
    HTMLInputElement,
    Event: class {},
    window: top,
    location: new URL(url),
    sessionStorage,
    document: {
      querySelector: () => captcha ? {} : null,
      querySelectorAll: (selector) => !form ? [] : selector === "#login_id" ? [username] : selector === "#login_pw" ? [password] : [],
    },
    setTimeout: (fn) => fn(),
  };
  const loginUrl = "https://cineaste.co.kr/bbs/login.php";
  return {
    run: (settings) => vm.runInNewContext(worker, context)({ loginUrl, cineaste: true, fields: ["#login_id", "#login_pw"], ...settings }),
    submits: () => submits,
    values,
    username: () => username.value,
  };
}

test("waits through the Cineaste bot check and marks the submission it makes", () => {
  const checking = cineastePage("https://cineaste.co.kr/bbs/login.php", { form: false });
  assert.equal(checking.run({ mode: "inspect" }), "waiting");
  assert.equal(checking.run({ mode: "login", username: "u", password: "p" }), "waiting");

  const page = cineastePage("https://cineaste.co.kr/bbs/login.php?url=%2F");
  assert.equal(page.run({ mode: "login", username: "u", password: "p" }), "submitted");
  assert.equal(page.username(), "u");
  assert.equal(page.submits(), 1);
  assert.equal(page.values.get("imauth-login-submitted"), "1");
});

test("reports Cineaste completion, rejection, and reCAPTCHA", () => {
  assert.equal(cineastePage("https://cineaste.co.kr/").run({ mode: "inspect" }), "complete");
  assert.equal(cineastePage("https://www.cineaste.co.kr/bbs/board.php").run({ mode: "inspect" }), "complete");
  assert.equal(cineastePage("https://cineaste.co.kr/bbs/login_check.php").run({ mode: "inspect" }), "waiting");
  const rejected = cineastePage("https://cineaste.co.kr/bbs/login.php", { rejected: "wrong password" });
  assert.equal(rejected.run({ mode: "inspect" }), "rejected");
  assert.equal(rejected.values.has("imauth-login-rejected"), false);
  assert.equal(cineastePage("https://cineaste.co.kr/bbs/login.php", { captcha: true }).run({ mode: "inspect" }), "challenge");
});

function novelpiaPage({ open = true, memNo = "0" } = {}) {
  class HTMLInputElement {
    get value() { return this.currentValue; }
    set value(value) { this.currentValue = value; }
    dispatchEvent() {}
    getClientRects() { return open ? [{}] : []; }
  }
  let submits = 0;
  const button = { type: "submit", getClientRects: () => [{}], hasAttribute: () => false, click: () => submits++ };
  const form = { method: "post", action: "https://novelpia.com/proc/login", querySelectorAll: () => [button] };
  const email = new HTMLInputElement();
  const password = new HTMLInputElement();
  password.type = "password";
  email.form = form;
  password.form = form;
  const values = new Map();
  const top = {};
  top.top = top;
  const context = {
    URL, HTMLInputElement, Event: class {}, window: top,
    location: new URL("https://novelpia.com/login/"),
    sessionStorage: {
      getItem: (key) => values.has(key) ? values.get(key) : null,
      setItem: (key, value) => values.set(key, value),
      removeItem: (key) => values.delete(key),
    },
    document: {
      scripts: [{ textContent: "var x = 1;" }, { textContent: `const mem_no = ${memNo};` }],
      querySelector: () => null,
      querySelectorAll: (selector) => selector.endsWith("[name=email]") ? [email] : selector.endsWith("[name=wd]") ? [password] : [],
    },
    setTimeout: (fn) => fn(),
  };
  const fields = ["#login_box input[name=email]", "#login_box input[name=wd]"];
  return {
    run: (settings) => vm.runInNewContext(worker, context)({ loginUrl: "https://novelpia.com/login/", fields, novelpia: true, ...settings }),
    submits: () => submits,
    values,
    email: () => email.value,
  };
}

test("fills the Novelpia dialog only once it is open and reports its rejection", () => {
  const closed = novelpiaPage({ open: false });
  assert.equal(closed.run({ mode: "login", username: "u@example.test", password: "p" }), "waiting");
  assert.equal(closed.submits(), 0);

  const page = novelpiaPage();
  assert.equal(page.run({ mode: "login", username: "u@example.test", password: "p" }), "submitted");
  assert.equal(page.email(), "u@example.test");
  assert.equal(page.submits(), 1);
  assert.equal(page.values.get("imauth-login-submitted"), "1");

  page.values.set("imauth-login-rejected", "비밀번호가 틀립니다");
  assert.equal(page.run({ mode: "inspect" }), "rejected");
  assert.equal(page.values.has("imauth-login-rejected"), false);
});

test("trusts only the Novelpia page, not its leftover cookies, for a signed-in member", () => {
  assert.equal(novelpiaPage({ memNo: "0" }).run({ mode: "inspect" }), "waiting");
  assert.equal(novelpiaPage({ memNo: "4013944" }).run({ mode: "inspect" }), "complete");
});
